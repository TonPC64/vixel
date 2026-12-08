use crate::error::AppError;
use bytes::Bytes;
use std::path::{Component, Path, PathBuf};

#[derive(Clone)]
pub struct FsSource {
    canonical_root: PathBuf,
    max_src_bytes: usize,
}

impl FsSource {
    pub fn new(root: &Path, max_src_bytes: usize) -> anyhow::Result<Self> {
        let canonical_root = std::fs::canonicalize(root).map_err(|e| {
            anyhow::anyhow!("failed to canonicalize fs_root '{}': {e}", root.display())
        })?;
        Ok(Self {
            canonical_root,
            max_src_bytes,
        })
    }

    pub async fn read_file(&self, rel_path: &str) -> Result<Bytes, AppError> {
        let trimmed = rel_path.trim_start_matches('/');
        if trimmed.is_empty() {
            return Err(AppError::BadRequest("empty local file path".into()));
        }

        let candidate_rel = Path::new(trimmed);
        // Reject parent-dir (`..`), root, or prefix components immediately
        for comp in candidate_rel.components() {
            if !matches!(comp, Component::Normal(_)) {
                return Err(AppError::Forbidden(
                    "path traversal components are forbidden".into(),
                ));
            }
        }

        let joined = self.canonical_root.join(candidate_rel);
        let canonical_target = tokio::fs::canonicalize(&joined).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                AppError::NotFound(format!("file not found: {trimmed}"))
            } else {
                AppError::Forbidden(format!("invalid file path: {e}"))
            }
        })?;

        // Defend against symlinks pointing outside canonical_root!
        if !canonical_target.starts_with(&self.canonical_root) {
            return Err(AppError::Forbidden(
                "symlink escape outside fs_root blocked".into(),
            ));
        }

        let meta = tokio::fs::metadata(&canonical_target)
            .await
            .map_err(|e| AppError::NotFound(e.to_string()))?;

        if !meta.is_file() {
            return Err(AppError::BadRequest(
                "target path is not a regular file".into(),
            ));
        }

        if meta.len() > self.max_src_bytes as u64 {
            return Err(AppError::PayloadTooLarge(format!(
                "local file size {} exceeds max_src_bytes {}",
                meta.len(),
                self.max_src_bytes
            )));
        }

        let data = tokio::fs::read(&canonical_target)
            .await
            .map_err(|e| AppError::Internal(format!("fs read error: {e}")))?;

        Ok(Bytes::from(data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_fs_source_reads_valid_and_blocks_traversal_dir_and_oversize() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ok.bin");
        std::fs::write(&file, b"hello").unwrap();
        let sub = dir.path().join("subdir");
        std::fs::create_dir(&sub).unwrap();

        let src = FsSource::new(dir.path(), 4).unwrap();
        assert!(matches!(
            src.read_file("").await,
            Err(AppError::BadRequest(_))
        ));
        assert!(matches!(
            src.read_file("../etc/passwd").await,
            Err(AppError::Forbidden(_))
        ));
        assert!(matches!(
            src.read_file("missing.bin").await,
            Err(AppError::NotFound(_))
        ));
        assert!(matches!(
            src.read_file("subdir").await,
            Err(AppError::BadRequest(_))
        ));
        assert!(matches!(
            src.read_file("ok.bin").await,
            Err(AppError::PayloadTooLarge(_))
        ));

        let src_ok = FsSource::new(dir.path(), 64).unwrap();
        assert_eq!(
            src_ok.read_file("/ok.bin").await.unwrap().as_ref(),
            b"hello"
        );
    }
}
