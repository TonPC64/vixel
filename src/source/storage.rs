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
