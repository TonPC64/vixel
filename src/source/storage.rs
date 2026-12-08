use crate::config::S3Config;
use crate::error::AppError;
use bytes::Bytes;
use opendal::{ErrorKind, Operator, services};

#[derive(Clone)]
pub struct StorageSource {
    default_bucket: String,
    base_cfg: S3Config,
    default_op: Operator,
    max_src_bytes: usize,
}

impl StorageSource {
    pub fn new(cfg: &S3Config, max_src_bytes: usize) -> anyhow::Result<Self> {
        let op = build_s3_operator(cfg, &cfg.bucket)?;
        Ok(Self {
            default_bucket: cfg.bucket.clone(),
            base_cfg: cfg.clone(),
            default_op: op,
            max_src_bytes,
        })
    }

    pub async fn fetch(&self, bucket_override: Option<&str>, key: &str) -> Result<Bytes, AppError> {
        let clean_key = key.trim_start_matches('/');
        if clean_key.is_empty() {
            return Err(AppError::BadRequest("empty S3 object key".into()));
        }

        let op = match bucket_override {
            Some(b) if !b.is_empty() && b != self.default_bucket => {
                build_s3_operator(&self.base_cfg, b)
                    .map_err(|e| AppError::Upstream(format!("invalid S3 bucket config: {e}")))?
            }
            _ => self.default_op.clone(),
        };

        let stat = op.stat(clean_key).await.map_err(|e| match e.kind() {
            ErrorKind::NotFound => AppError::NotFound(format!("s3 key not found: {clean_key}")),
            ErrorKind::PermissionDenied => AppError::Forbidden(e.to_string()),
            _ => AppError::Upstream(format!("s3 stat error: {e}")),
        })?;

        if stat.content_length() > self.max_src_bytes as u64 {
            return Err(AppError::PayloadTooLarge(format!(
                "s3 object size {} exceeds max_src_bytes {}",
                stat.content_length(),
                self.max_src_bytes
            )));
        }

        let buf = op.read(clean_key).await.map_err(|e| match e.kind() {
            ErrorKind::NotFound => AppError::NotFound(format!("s3 key not found: {clean_key}")),
            _ => AppError::Upstream(format!("s3 read error: {e}")),
        })?;

        Ok(buf.to_bytes())
    }
}

pub fn build_s3_operator(cfg: &S3Config, bucket: &str) -> anyhow::Result<Operator> {
    let mut builder = services::S3::default().bucket(bucket).region(&cfg.region);

    if let Some(ref ep) = cfg.endpoint {
        builder = builder.endpoint(ep);
    }
    if let Some(ref ak) = cfg.access_key_id {
        builder = builder.access_key_id(ak);
    }
    if let Some(ref sk) = cfg.secret_access_key {
        builder = builder.secret_access_key(sk);
    }
    if let Some(ref root) = cfg.root {
        builder = builder.root(root);
    }

    let op = Operator::new(builder)?.finish();
    Ok(op)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_storage_source_validates_key_and_fetches_from_mock_s3() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    loop {
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first_line = req.lines().next().unwrap_or("");
                        let resp = if first_line.starts_with("HEAD ")
                            && first_line.contains("ok.jpg")
                        {
                            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nETag: \"abc\"\r\n\r\n"
                                .to_vec()
                        } else if first_line.starts_with("GET ") && first_line.contains("ok.jpg") {
                            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nJPEG".to_vec()
                        } else if first_line.starts_with("HEAD ") && first_line.contains("big.jpg")
                        {
                            b"HTTP/1.1 200 OK\r\nContent-Length: 999\r\n\r\n".to_vec()
                        } else if first_line.starts_with("HEAD ")
                            && first_line.contains("denied.jpg")
                        {
                            b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".to_vec()
                        } else {
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec()
                        };
                        if sock.write_all(&resp).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });

        let cfg = S3Config {
            bucket: "default-bucket".into(),
            region: "us-east-1".into(),
            endpoint: Some(format!("http://{addr}")),
            access_key_id: Some("ak".into()),
            secret_access_key: Some("sk".into()),
            root: Some("/images".into()),
        };
        let src = StorageSource::new(&cfg, 16).unwrap();

        assert!(matches!(
            src.fetch(None, "").await,
            Err(AppError::BadRequest(_))
        ));
        assert_eq!(src.fetch(None, "/ok.jpg").await.unwrap().as_ref(), b"JPEG");
        assert_eq!(
            src.fetch(Some("other-bucket"), "ok.jpg")
                .await
                .unwrap()
                .as_ref(),
            b"JPEG"
        );
        assert!(matches!(
            src.fetch(None, "big.jpg").await,
            Err(AppError::PayloadTooLarge(_))
        ));
        assert!(matches!(
            src.fetch(None, "missing.jpg").await,
            Err(AppError::NotFound(_))
        ));
        assert!(matches!(
            src.fetch(None, "denied.jpg").await,
            Err(AppError::Forbidden(_))
        ));
    }
}
