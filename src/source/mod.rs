pub mod fs;
pub mod http;
pub mod storage;
pub mod upload;

use crate::config::AppConfig;
use crate::error::AppError;
use crate::source::fs::FsSource;
use crate::source::http::HttpSource;
#[cfg(feature = "azblob")]
use crate::source::storage::AzblobSource;
#[cfg(feature = "gcs")]
use crate::source::storage::GcsSource;
use crate::source::storage::StorageSource;
use bytes::Bytes;

#[derive(Debug, Clone)]
pub enum SourceRef {
    RemoteUrl(String),
    LocalFile(String),
    S3 {
        bucket: Option<String>,
        key: String,
    },
    Gcs {
        bucket: Option<String>,
        key: String,
    },
    Azblob {
        container: Option<String>,
        key: String,
    },
    InlineBytes {
        bytes: Bytes,
        blake3_hex: String,
    },
}

impl SourceRef {
    pub fn from_inline(bytes: Bytes) -> Self {
        let hash = blake3::hash(&bytes).to_hex().to_string();
        Self::InlineBytes {
            bytes,
            blake3_hex: hash,
        }
    }

    /// Canonical identifier hashed into the Unified Cache Key.
    pub fn canonical_id(&self) -> String {
        match self {
            Self::RemoteUrl(u) => format!("url:{u}"),
            Self::LocalFile(p) => format!("fs:{}", p.trim_start_matches('/')),
            Self::S3 { bucket, key } => {
                format!(
                    "s3:{}/{}",
                    bucket.as_deref().unwrap_or("_default"),
                    key.trim_start_matches('/')
                )
            }
            Self::Gcs { bucket, key } => {
                format!(
                    "gs:{}/{}",
                    bucket.as_deref().unwrap_or("_default"),
                    key.trim_start_matches('/')
                )
            }
            Self::Azblob { container, key } => {
                format!(
                    "azblob:{}/{}",
                    container.as_deref().unwrap_or("_default"),
                    key.trim_start_matches('/')
                )
            }
            Self::InlineBytes { blake3_hex, .. } => format!("body:{blake3_hex}"),
        }
    }
}

#[derive(Clone)]
pub struct SourceResolver {
    http: HttpSource,
    fs: Option<FsSource>,
    storage: Option<StorageSource>,
    #[cfg(feature = "gcs")]
    gcs: Option<GcsSource>,
    #[cfg(feature = "azblob")]
    azblob: Option<AzblobSource>,
    max_src_bytes: usize,
}

impl SourceResolver {
    pub fn new(cfg: &AppConfig) -> anyhow::Result<Self> {
        let http = HttpSource::new(cfg)?;
        let fs = match cfg.fs_root {
            Some(ref root) => Some(FsSource::new(root, cfg.max_src_bytes)?),
            None => None,
        };
        let storage = match cfg.s3 {
            Some(ref s3_cfg) => Some(StorageSource::new(s3_cfg, cfg.max_src_bytes)?),
            None => None,
        };
        #[cfg(feature = "gcs")]
        let gcs = match cfg.gcs {
            Some(ref gcs_cfg) => Some(GcsSource::new(gcs_cfg, cfg.max_src_bytes)?),
            None => None,
        };
        #[cfg(feature = "azblob")]
        let azblob = match cfg.azblob {
            Some(ref az_cfg) => Some(AzblobSource::new(az_cfg, cfg.max_src_bytes)?),
            None => None,
        };
        Ok(Self {
            http,
            fs,
            storage,
            #[cfg(feature = "gcs")]
            gcs,
            #[cfg(feature = "azblob")]
            azblob,
            max_src_bytes: cfg.max_src_bytes,
        })
    }

    pub fn max_src_bytes(&self) -> usize {
        self.max_src_bytes
    }

    /// Parses a proxy path tail into `SourceRef`, normalizing collapsed slashes (`https:/foo` -> `https://foo`).
    pub fn parse_proxy_target(&self, raw: &str) -> Result<SourceRef, AppError> {
        let raw = raw.trim_start_matches('/');
        if raw.is_empty() {
            return Err(AppError::BadRequest(
                "missing source target in proxy URL".into(),
            ));
        }

        if let Some(rest) = raw
            .strip_prefix("fs:///")
            .or_else(|| raw.strip_prefix("fs:/"))
        {
            return Ok(SourceRef::LocalFile(rest.to_string()));
        }

        if let Some(rest) = raw
            .strip_prefix("s3://")
            .or_else(|| raw.strip_prefix("s3:/"))
        {
            let rest = rest.trim_start_matches('/');
            if let Some((bucket, key)) = rest.split_once('/') {
                return Ok(SourceRef::S3 {
                    bucket: Some(bucket.to_string()),
                    key: key.to_string(),
                });
            }
            return Err(AppError::BadRequest(
                "s3:// proxy target must be s3://<bucket>/<key>".into(),
            ));
        }

        if let Some(rest) = raw
            .strip_prefix("gs://")
            .or_else(|| raw.strip_prefix("gs:/"))
        {
            let rest = rest.trim_start_matches('/');
            if let Some((bucket, key)) = rest.split_once('/') {
                return Ok(SourceRef::Gcs {
                    bucket: Some(bucket.to_string()),
                    key: key.to_string(),
                });
            }
            return Err(AppError::BadRequest(
                "gs:// proxy target must be gs://<bucket>/<key>".into(),
            ));
        }

        if let Some(rest) = raw
            .strip_prefix("azblob://")
            .or_else(|| raw.strip_prefix("azblob:/"))
        {
            let rest = rest.trim_start_matches('/');
            if let Some((container, key)) = rest.split_once('/') {
                return Ok(SourceRef::Azblob {
                    container: Some(container.to_string()),
                    key: key.to_string(),
                });
            }
            return Err(AppError::BadRequest(
                "azblob:// proxy target must be azblob://<container>/<key>".into(),
            ));
        }

        // Normalize `https:/example.com` or `http:/example.com` when reverse proxies merge `//` -> `/`
        let normalized_url = if let Some(rest) = raw.strip_prefix("https://") {
            format!("https://{rest}")
        } else if let Some(rest) = raw.strip_prefix("https:/") {
            format!("https://{rest}")
        } else if let Some(rest) = raw.strip_prefix("http://") {
            format!("http://{rest}")
        } else if let Some(rest) = raw.strip_prefix("http:/") {
            format!("http://{rest}")
        } else {
            return Err(AppError::BadRequest(format!(
                "unsupported proxy source '{raw}' (expected http://, https://, fs:///, or s3://)"
            )));
        };

        // Pre-validate URL & SSRF literal IP / host allowlist before cache lookup!
        self.http.validate_url(&normalized_url)?;
        Ok(SourceRef::RemoteUrl(normalized_url))
    }

    pub async fn fetch(&self, src: &SourceRef) -> Result<Bytes, AppError> {
        match src {
            SourceRef::RemoteUrl(url) => self.http.fetch(url).await,
            SourceRef::LocalFile(rel_path) => {
                let fs = self.fs.as_ref().ok_or_else(|| {
                    AppError::Forbidden(
                        "local filesystem source is disabled (fs_root unset)".into(),
                    )
                })?;
                fs.read_file(rel_path).await
            }
            SourceRef::S3 { bucket, key } => {
                let st = self.storage.as_ref().ok_or_else(|| {
                    AppError::Forbidden("S3 object storage source is not configured".into())
                })?;
                st.fetch(bucket.as_deref(), key).await
            }
            SourceRef::Gcs { bucket, key } => {
                #[cfg(feature = "gcs")]
                {
                    let gcs = self.gcs.as_ref().ok_or_else(|| {
                        AppError::Forbidden("GCS object storage source is not configured".into())
                    })?;
                    gcs.fetch(bucket.as_deref(), key).await
                }
                #[cfg(not(feature = "gcs"))]
                {
                    let _ = (bucket, key);
                    Err(AppError::UnsupportedFormat(
                        "GCS support is disabled in this build".into(),
                    ))
                }
            }
            SourceRef::Azblob { container, key } => {
                #[cfg(feature = "azblob")]
                {
                    let az = self.azblob.as_ref().ok_or_else(|| {
                        AppError::Forbidden("Azure Blob storage source is not configured".into())
                    })?;
                    az.fetch(container.as_deref(), key).await
                }
                #[cfg(not(feature = "azblob"))]
                {
                    let _ = (container, key);
                    Err(AppError::UnsupportedFormat(
                        "Azure Blob support is disabled in this build".into(),
                    ))
                }
            }
            SourceRef::InlineBytes { bytes, .. } => Ok(bytes.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cgroup::SystemResources;

    #[test]
    fn test_parse_proxy_target_schemes_and_slash_normalization() {
        let cfg = AppConfig::auto_tuned(&SystemResources::detect());
        let resolver = SourceResolver::new(&cfg).unwrap();

        // Reverse-proxy collapsed `https:/` -> `https://`
        match resolver
            .parse_proxy_target("https:/images.example.com/pic.jpg?v=1")
            .unwrap()
        {
            SourceRef::RemoteUrl(u) => assert_eq!(u, "https://images.example.com/pic.jpg?v=1"),
            other => panic!("unexpected variant: {other:?}"),
        }

        // S3 bucket + key
        match resolver
            .parse_proxy_target("s3://media-bucket/avatars/u1.png")
            .unwrap()
        {
            SourceRef::S3 { bucket, key } => {
                assert_eq!(bucket.as_deref(), Some("media-bucket"));
                assert_eq!(key, "avatars/u1.png");
            }
            other => panic!("unexpected variant: {other:?}"),
        }

        // Local filesystem scheme
        match resolver
            .parse_proxy_target("fs:///2026/banner.webp")
            .unwrap()
        {
            SourceRef::LocalFile(p) => assert_eq!(p, "2026/banner.webp"),
            other => panic!("unexpected variant: {other:?}"),
        }

        // http:/ slash normalization, canonical_id, and error branches
        assert!(matches!(
            resolver.parse_proxy_target("http:/example.com/a.jpg"),
            Ok(SourceRef::RemoteUrl(ref u)) if u == "http://example.com/a.jpg"
        ));
        assert!(resolver.parse_proxy_target("").is_err());
        assert!(resolver.parse_proxy_target("s3://bucket-only").is_err());
        assert!(resolver.parse_proxy_target("ftp://example.com/a").is_err());

        let inline = SourceRef::from_inline(Bytes::from_static(b"abc"));
        assert!(inline.canonical_id().starts_with("body:"));
        assert_eq!(
            SourceRef::S3 {
                bucket: None,
                key: "/k.png".into()
            }
            .canonical_id(),
            "s3:_default/k.png"
        );
        assert_eq!(
            SourceRef::LocalFile("/a/b.png".into()).canonical_id(),
            "fs:a/b.png"
        );
        assert!(matches!(
            resolver.parse_proxy_target("gs://my-gcs/pic.jpg"),
            Ok(SourceRef::Gcs { bucket: Some(ref b), ref key }) if b == "my-gcs" && key == "pic.jpg"
        ));
        assert!(matches!(
            resolver.parse_proxy_target("azblob://my-az/pic.png"),
            Ok(SourceRef::Azblob { container: Some(ref c), ref key }) if c == "my-az" && key == "pic.png"
        ));
        assert!(resolver.parse_proxy_target("gs://onlybucket").is_err());
        assert!(
            resolver
                .parse_proxy_target("azblob://onlycontainer")
                .is_err()
        );
        assert_eq!(
            SourceRef::Gcs {
                bucket: Some("b".into()),
                key: "/k.png".into()
            }
            .canonical_id(),
            "gs:b/k.png"
        );
        assert_eq!(
            SourceRef::Azblob {
                container: Some("c".into()),
                key: "/k.png".into()
            }
            .canonical_id(),
            "azblob:c/k.png"
        );
        assert_eq!(resolver.max_src_bytes(), cfg.max_src_bytes);
    }

    #[tokio::test]
    async fn test_source_resolver_fetch_disabled_and_fs_inline() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pic.bin"), b"HELLO").unwrap();

        let mut cfg = AppConfig::auto_tuned(&SystemResources::detect());
        let no_fs = SourceResolver::new(&cfg).unwrap();
        assert!(matches!(
            no_fs.fetch(&SourceRef::LocalFile("pic.bin".into())).await,
            Err(AppError::Forbidden(_))
        ));
        assert!(matches!(
            no_fs
                .fetch(&SourceRef::S3 {
                    bucket: None,
                    key: "k".into()
                })
                .await,
            Err(AppError::Forbidden(_))
        ));
        let inline = SourceRef::from_inline(Bytes::from_static(b"INLINE"));
        assert_eq!(no_fs.fetch(&inline).await.unwrap().as_ref(), b"INLINE");

        cfg.fs_root = Some(dir.path().to_path_buf());
        let with_fs = SourceResolver::new(&cfg).unwrap();
        assert_eq!(
            with_fs
                .fetch(&SourceRef::LocalFile("pic.bin".into()))
                .await
                .unwrap()
                .as_ref(),
            b"HELLO"
        );
    }
}
