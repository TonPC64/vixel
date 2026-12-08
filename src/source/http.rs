use crate::config::AppConfig;
use crate::error::AppError;
use bytes::{Bytes, BytesMut};
use futures_util::StreamExt;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use ipnet::IpNet;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use url::Url;

#[derive(Clone)]
pub struct HttpSource {
    client: reqwest::Client,
    allowed_hosts: Option<Arc<GlobSet>>,
    allow_private_ips: bool,
    max_src_bytes: usize,
}

struct SafeDnsResolver {
    allow_private_ips: bool,
    blocked_nets: Vec<IpNet>,
}

impl SafeDnsResolver {
    fn new(allow_private_ips: bool) -> Self {
        let cidrs = [
            "0.0.0.0/8",
            "10.0.0.0/8",
            "100.64.0.0/10",
            "127.0.0.0/8",
            "169.254.0.0/16",
            "172.16.0.0/12",
            "192.0.0.0/24",
            "192.0.2.0/24",
            "192.168.0.0/16",
            "198.18.0.0/15",
            "198.51.100.0/24",
            "203.0.113.0/24",
            "224.0.0.0/4",
            "240.0.0.0/4",
            "::/128",
            "::1/128",
            "fc00::/7",
            "fe80::/10",
            "ff00::/8",
        ];
        let blocked_nets = cidrs
            .iter()
            .filter_map(|c| c.parse::<IpNet>().ok())
            .collect();
        Self {
            allow_private_ips,
            blocked_nets,
        }
    }

    fn is_ip_allowed(&self, ip: IpAddr) -> bool {
        if self.allow_private_ips {
            return true;
        }
        // Unwrap IPv4-mapped IPv6 (e.g., ::ffff:127.0.0.1) so attackers cannot bypass IPv4 blocks!
        let canonical_ip = match ip {
            IpAddr::V6(v6) => v6
                .to_ipv4_mapped()
                .map(IpAddr::V4)
                .unwrap_or(IpAddr::V6(v6)),
            IpAddr::V4(v4) => IpAddr::V4(v4),
        };
        !self
            .blocked_nets
            .iter()
            .any(|net| net.contains(&canonical_ip))
    }
}

impl Resolve for SafeDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let allow_private = self.allow_private_ips;
        let blocked = self.blocked_nets.clone();
        Box::pin(async move {
            let guard = SafeDnsResolver {
                allow_private_ips: allow_private,
                blocked_nets: blocked,
            };
            let lookup = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let safe_addrs: Vec<SocketAddr> = lookup
                .filter(|addr| guard.is_ip_allowed(addr.ip()))
                .collect();

            if safe_addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "SSRF guard blocked private/reserved IP resolution for host '{}'",
                        name.as_str()
                    ),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }

            let iter: Addrs = Box::new(safe_addrs.into_iter());
            Ok(iter)
        })
    }
}

impl HttpSource {
    pub fn new(cfg: &AppConfig) -> anyhow::Result<Self> {
        let allowed_hosts = if cfg.allowed_hosts.is_empty() {
            None
        } else {
            let mut builder = GlobSetBuilder::new();
            for pat in &cfg.allowed_hosts {
                let glob = GlobBuilder::new(pat).case_insensitive(true).build()?;
                builder.add(glob);
            }
            Some(Arc::new(builder.build()?))
        };

        let allowed_clone = allowed_hosts.clone();
        let redirect_policy = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many upstream redirects (max 5)");
            }
            let next_url = attempt.url();
            if !matches!(next_url.scheme(), "http" | "https") {
                return attempt.error("redirect to unsupported URL scheme blocked");
            }
            if let Some(ref set) = allowed_clone {
                let host = next_url.host_str().unwrap_or("");
                if !set.is_match(host) {
                    return attempt.error("redirect to non-allowlisted host blocked");
                }
            }
            attempt.follow()
        });

        let resolver = Arc::new(SafeDnsResolver::new(cfg.allow_private_ips));

        let client = reqwest::Client::builder()
            .dns_resolver(resolver)
            .redirect(redirect_policy)
            .user_agent(&cfg.http_user_agent)
            .timeout(Duration::from_secs(cfg.http_timeout_secs.max(1)))
            .connect_timeout(Duration::from_secs(5))
            .pool_max_idle_per_host(32)
            .build()?;

        Ok(Self {
            client,
            allowed_hosts,
            allow_private_ips: cfg.allow_private_ips,
            max_src_bytes: cfg.max_src_bytes,
        })
    }

    pub fn validate_url(&self, raw_url: &str) -> Result<Url, AppError> {
        let parsed = Url::parse(raw_url)
            .map_err(|e| AppError::BadRequest(format!("invalid source URL '{raw_url}': {e}")))?;

        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(AppError::BadRequest(format!(
                "unsupported URL scheme '{}'",
                parsed.scheme()
            )));
        }

        let host = parsed
            .host_str()
            .ok_or_else(|| AppError::BadRequest("source URL missing host".into()))?;

        if let Some(ref allowlist) = self.allowed_hosts
            && !allowlist.is_match(host)
        {
            return Err(AppError::Forbidden(format!(
                "host '{host}' is not in allowed_hosts"
            )));
        }

        // Also block literal IP literals immediately before even touching reqwest
        if !self.allow_private_ips {
            let trimmed_host = host.trim_start_matches('[').trim_end_matches(']');
            if let Ok(ip) = trimmed_host.parse::<IpAddr>() {
                let checker = SafeDnsResolver::new(false);
                if !checker.is_ip_allowed(ip) {
                    return Err(AppError::Forbidden(format!(
                        "SSRF guard blocked literal private/reserved IP '{ip}'"
                    )));
                }
            }
        }

        Ok(parsed)
    }

    pub async fn fetch(&self, raw_url: &str) -> Result<Bytes, AppError> {
        let url = self.validate_url(raw_url)?;

        let resp = self.client.get(url).send().await.map_err(|e| {
            let msg = e.to_string();
            if e.is_timeout() {
                AppError::UpstreamTimeout
            } else if msg.contains("SSRF guard")
                || msg.contains("PermissionDenied")
                || msg.contains("non-allowlisted")
            {
                AppError::Forbidden(msg)
            } else {
                AppError::Upstream(msg)
            }
        })?;

        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(AppError::NotFound(format!(
                "upstream returned 404 for {raw_url}"
            )));
        }
        if !status.is_success() {
            return Err(AppError::Upstream(format!(
                "upstream returned HTTP {}",
                status.as_u16()
            )));
        }

        if let Some(len) = resp.content_length()
            && len > self.max_src_bytes as u64
        {
            return Err(AppError::PayloadTooLarge(format!(
                "upstream Content-Length {len} exceeds max_src_bytes {}",
                self.max_src_bytes
            )));
        }

        let initial_cap = resp
            .content_length()
            .map(|l| (l as usize).min(self.max_src_bytes))
            .unwrap_or(64 * 1024);

        let mut buf = BytesMut::with_capacity(initial_cap);
        let mut stream = resp.bytes_stream();

        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res.map_err(|e| {
                if e.is_timeout() {
                    AppError::UpstreamTimeout
                } else {
                    AppError::Upstream(format!("stream read error: {e}"))
                }
            })?;

            if buf.len() + chunk.len() > self.max_src_bytes {
                return Err(AppError::PayloadTooLarge(format!(
                    "upstream stream exceeded max_src_bytes ({})",
                    self.max_src_bytes
                )));
            }
            buf.extend_from_slice(&chunk);
        }

        Ok(buf.freeze())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ssrf_ip_filter_blocks_all_reserved_and_mapped_ranges() {
        let guard = SafeDnsResolver::new(false);
        for blocked in [
            "0.0.0.0",
            "127.0.0.1",
            "10.0.0.42",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.1.1",
            "::1",
            "fe80::1",
            "fc00::1234",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
        ] {
            let ip: IpAddr = blocked.parse().unwrap();
            assert!(
                !guard.is_ip_allowed(ip),
                "expected SSRF block for {blocked}"
            );
        }

        for public in [
            "93.184.216.34",
            "1.1.1.1",
            "172.32.0.1",
            "2606:2800:220:1:248:1893:25c8:1946",
        ] {
            let ip: IpAddr = public.parse().unwrap();
            assert!(
                guard.is_ip_allowed(ip),
                "expected public IP allowed: {public}"
            );
        }
    }

    #[tokio::test]
    async fn test_http_source_fetch_validates_scheme_status_and_size_limits() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let resp = if req.contains("GET /ok ") {
                        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"
                            .to_vec()
                    } else if req.contains("GET /big ") {
                        let body = "0123456789".repeat(10);
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{body}"
                        )
                        .into_bytes()
                    } else if req.contains("GET /chunked_big ") {
                        let body = "0123456789abcdef";
                        format!(
                            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
                            body.len(),
                            body
                        )
                        .into_bytes()
                    } else if req.contains("GET /redir ") {
                        b"HTTP/1.1 302 Found\r\nLocation: /ok\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_vec()
                    } else if req.contains("GET /loop ") {
                        b"HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_vec()
                    } else {
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_vec()
                    };
                    let _ = sock.write_all(&resp).await;
                });
            }
        });

        let sys = crate::cgroup::SystemResources::detect();
        let mut cfg = AppConfig::auto_tuned(&sys);
        cfg.allow_private_ips = true;
        cfg.max_src_bytes = 8;
        let src = HttpSource::new(&cfg).unwrap();

        assert_eq!(
            src.fetch(&format!("http://{addr}/ok"))
                .await
                .unwrap()
                .as_ref(),
            b"hello"
        );
        assert!(src.fetch(&format!("http://{addr}/missing")).await.is_err());
        assert!(matches!(
            src.fetch(&format!("http://{addr}/big")).await,
            Err(AppError::PayloadTooLarge(_))
        ));
        assert!(matches!(
            src.fetch(&format!("http://{addr}/chunked_big")).await,
            Err(AppError::PayloadTooLarge(_))
        ));
        assert!(src.fetch(&format!("ftp://{addr}/ok")).await.is_err());
        assert!(src.fetch("not a url").await.is_err());

        // Redirect follows Location safely when allow_private_ips = true; loop hits max redirects
        assert_eq!(
            src.fetch(&format!("http://{addr}/redir"))
                .await
                .unwrap()
                .as_ref(),
            b"hello"
        );
        assert!(src.fetch(&format!("http://{addr}/loop")).await.is_err());

        // Wildcard allowed_hosts check
        let mut wild_cfg = AppConfig::auto_tuned(&sys);
        wild_cfg.allowed_hosts = vec!["*.example.com".into()];
        let wild_src = HttpSource::new(&wild_cfg).unwrap();
        assert!(
            wild_src
                .validate_url("https://cdn.example.com/a.png")
                .is_ok()
        );
        assert!(wild_src.validate_url("https://evil.org/a.png").is_err());

        // Private IP blocked when allow_private_ips = false
        let mut strict_cfg = AppConfig::auto_tuned(&sys);
        strict_cfg.allow_private_ips = false;
        let strict_src = HttpSource::new(&strict_cfg).unwrap();
        assert!(matches!(
            strict_src.fetch(&format!("http://{addr}/ok")).await,
            Err(AppError::Forbidden(_))
        ));
        assert!(
            strict_src
                .validate_url("http://user:pass@127.0.0.1/ok")
                .is_err()
        );
        assert!(strict_src.validate_url("http://[::1]/ok").is_err());

        // Host allowlist blocks unlisted hosts
        cfg.allowed_hosts = vec!["cdn.example.com".into()];
        let restricted = HttpSource::new(&cfg).unwrap();
        assert!(matches!(
            restricted.fetch(&format!("http://{addr}/ok")).await,
            Err(AppError::Forbidden(_))
        ));
    }
}
