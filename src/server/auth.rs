use crate::config::{AppConfig, SecurityMode};
use crate::error::AppError;
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD},
};
use hmac::{Hmac, Mac};
use http::HeaderMap;
use sha2::Sha256;
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone)]
pub struct SecurityGuard {
    security_mode: SecurityMode,
    hmac_keys: Vec<Vec<u8>>,
    allow_unsigned: bool,
    api_keys: Vec<Vec<u8>>,
}

impl SecurityGuard {
    pub fn new(cfg: &AppConfig) -> Self {
        let allow_unsigned = match cfg.security_mode {
            SecurityMode::Public => false,
            SecurityMode::Dev => cfg.allow_unsigned,
        };
        Self {
            security_mode: cfg.security_mode,
            hmac_keys: cfg
                .hmac_keys
                .iter()
                .map(|k| k.as_bytes().to_vec())
                .collect(),
            allow_unsigned,
            api_keys: cfg.api_keys.iter().map(|k| k.as_bytes().to_vec()).collect(),
        }
    }

    /// Computes URL-safe unpadded Base64 HMAC-SHA256 signature over `<options>/<source>`.
    pub fn sign_path(secret: &str, payload: &str) -> String {
        let mut mac =
            HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key size");
        mac.update(payload.as_bytes());
        let tag = mac.finalize().into_bytes();
        URL_SAFE_NO_PAD.encode(tag)
    }

    /// Verifies `/px/{sig}/{options}/{target}` in constant time across primary + rollover HMAC keys.
    pub fn verify_proxy_signature(&self, sig: &str, signed_payload: &str) -> Result<(), AppError> {
        if sig.eq_ignore_ascii_case("unsafe") || sig == "-" {
            if self.allow_unsigned {
                return Ok(());
            }
            return Err(AppError::Unauthorized(
                "unsigned proxy URLs are disabled".into(),
            ));
        }

        if self.hmac_keys.is_empty() {
            if self.allow_unsigned {
                return Ok(());
            }
            return Err(AppError::Unauthorized("no HMAC keys configured".into()));
        }

        let provided_bytes = decode_signature_bytes(sig)
            .ok_or_else(|| AppError::Unauthorized("malformed signature encoding".into()))?;

        for key in &self.hmac_keys {
            let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key size");
            mac.update(signed_payload.as_bytes());
            let expected = mac.finalize().into_bytes();
            if provided_bytes.len() == expected.len()
                && bool::from(provided_bytes.as_slice().ct_eq(expected.as_slice()))
            {
                return Ok(());
            }
        }

        Err(AppError::Unauthorized("invalid HMAC URL signature".into()))
    }

    /// Verifies `X-API-Key`, `API-Key`, or `Authorization: Bearer <key>` on REST endpoints if configured
    /// (or always in `SecurityMode::Public`).
    pub fn verify_api_key(&self, headers: &HeaderMap) -> Result<(), AppError> {
        if self.api_keys.is_empty() {
            if self.security_mode == SecurityMode::Public {
                return Err(AppError::Unauthorized(
                    "API key required in public security mode".into(),
                ));
            }
            return Ok(());
        }

        let candidate = headers
            .get("x-api-key")
            .or_else(|| headers.get("api-key"))
            .and_then(|v| v.to_str().ok())
            .or_else(|| {
                headers
                    .get(http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.strip_prefix("Bearer "))
            })
            .map(str::trim);

        let Some(provided) = candidate else {
            return Err(AppError::Unauthorized("missing API-Key header".into()));
        };

        let p_bytes = provided.as_bytes();
        for valid in &self.api_keys {
            if p_bytes.len() == valid.len() && bool::from(p_bytes.ct_eq(valid.as_slice())) {
                return Ok(());
            }
        }

        Err(AppError::Unauthorized("invalid API-Key".into()))
    }
}

fn decode_signature_bytes(sig: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD
        .decode(sig)
        .or_else(|_| URL_SAFE.decode(sig))
        .or_else(|_| STANDARD.decode(sig))
        .or_else(|_| hex::decode(sig))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cgroup::SystemResources;

    #[test]
    fn test_hmac_sign_verify_and_key_rotation() {
        let mut cfg = AppConfig::auto_tuned(&SystemResources::detect());
        cfg.hmac_keys = vec!["new-primary-key".into(), "old-rollover-key".into()];
        cfg.allow_unsigned = false;
        let guard = SecurityGuard::new(&cfg);

        let payload = "300x200,smart/https://images.example.com/hero.jpg";
        let sig_new = SecurityGuard::sign_path("new-primary-key", payload);
        let sig_old = SecurityGuard::sign_path("old-rollover-key", payload);

        assert!(guard.verify_proxy_signature(&sig_new, payload).is_ok());
        assert!(guard.verify_proxy_signature(&sig_old, payload).is_ok());
        assert!(guard.verify_proxy_signature("unsafe", payload).is_err());
        assert!(
            guard
                .verify_proxy_signature(&sig_new, "400x400/https://images.example.com/hero.jpg")
                .is_err()
        );
        assert!(
            guard
                .verify_proxy_signature("not!valid!b64", payload)
                .is_err()
        );

        let mut open_cfg = AppConfig::auto_tuned(&SystemResources::detect());
        open_cfg.allow_unsigned = true;
        let open_guard = SecurityGuard::new(&open_cfg);
        assert!(open_guard.verify_proxy_signature("unsafe", payload).is_ok());
        assert!(
            open_guard
                .verify_proxy_signature("anything", payload)
                .is_ok()
        );
        open_cfg.allow_unsigned = false;
        assert!(
            SecurityGuard::new(&open_cfg)
                .verify_proxy_signature("anything", payload)
                .is_err()
        );
    }

    #[test]
    fn test_api_key_header_and_bearer_token() {
        let mut cfg = AppConfig::auto_tuned(&SystemResources::detect());
        cfg.api_keys = vec!["svc-token-123".into()];
        let guard = SecurityGuard::new(&cfg);

        let empty = HeaderMap::new();
        assert!(guard.verify_api_key(&empty).is_err());

        let mut wrong = HeaderMap::new();
        wrong.insert("x-api-key", "wrong-key".parse().unwrap());
        assert!(guard.verify_api_key(&wrong).is_err());

        let mut h1 = HeaderMap::new();
        h1.insert("x-api-key", "svc-token-123".parse().unwrap());
        assert!(guard.verify_api_key(&h1).is_ok());

        let mut h2 = HeaderMap::new();
        h2.insert(
            http::header::AUTHORIZATION,
            "Bearer svc-token-123".parse().unwrap(),
        );
        assert!(guard.verify_api_key(&h2).is_ok());
    }

    #[test]
    fn test_security_guard_public_mode_fails_closed() {
        let mut cfg = AppConfig::auto_tuned(&SystemResources::detect());
        cfg.security_mode = SecurityMode::Public;
        // Even if misconfigured in-memory without validate(), SecurityGuard fails closed.
        cfg.allow_unsigned = true;
        cfg.hmac_keys.clear();
        cfg.api_keys.clear();

        let guard = SecurityGuard::new(&cfg);
        assert!(
            guard
                .verify_proxy_signature("unsafe", "300x200/https://example.com/a.jpg")
                .is_err()
        );
        assert!(
            guard
                .verify_proxy_signature("-", "300x200/https://example.com/a.jpg")
                .is_err()
        );
        assert!(guard.verify_api_key(&HeaderMap::new()).is_err());
    }
}
