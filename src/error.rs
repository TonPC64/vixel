#[cfg(not(target_arch = "wasm32"))]
use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
#[cfg(not(target_arch = "wasm32"))]
use serde::Serialize;

#[derive(Debug, Clone, thiserror::Error)]
pub enum AppError {
    #[error("invalid parameters: {0}")]
    BadRequest(String),

    #[error("unauthorized: {0}")]
    Unauthorized(String),

    #[error("forbidden: {0}")]
    Forbidden(String),

    #[error("source not found: {0}")]
    NotFound(String),

    #[error("payload too large: {0}")]
    PayloadTooLarge(String),

    #[error("unsupported image format: {0}")]
    UnsupportedFormat(String),

    #[error("image dimensions or memory exceed safety limits: {0}")]
    ImageBomb(String),

    #[error("server overloaded, pixel memory budget exhausted: {0}")]
    Overloaded(String),

    #[error("upstream fetch error: {0}")]
    Upstream(String),

    #[error("upstream request timed out")]
    UpstreamTimeout,

    #[error("image processing error: {0}")]
    Processing(String),

    #[error("internal server error: {0}")]
    Internal(String),
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize)]
struct ErrorBody {
    error: String,
    code: u16,
}

#[cfg(not(target_arch = "wasm32"))]
impl AppError {
    pub fn status_code(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedFormat(_) => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::ImageBomb(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Overloaded(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::Upstream(_) => StatusCode::BAD_GATEWAY,
            Self::UpstreamTimeout => StatusCode::GATEWAY_TIMEOUT,
            Self::Processing(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status_code();
        let body = ErrorBody {
            error: self.to_string(),
            code: status.as_u16(),
        };
        (status, Json(body)).into_response()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn test_all_app_error_status_codes_and_responses() {
        let cases = [
            (AppError::BadRequest("b".into()), StatusCode::BAD_REQUEST),
            (AppError::Unauthorized("u".into()), StatusCode::UNAUTHORIZED),
            (AppError::Forbidden("f".into()), StatusCode::FORBIDDEN),
            (AppError::NotFound("n".into()), StatusCode::NOT_FOUND),
            (
                AppError::PayloadTooLarge("p".into()),
                StatusCode::PAYLOAD_TOO_LARGE,
            ),
            (
                AppError::UnsupportedFormat("uf".into()),
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ),
            (
                AppError::ImageBomb("ib".into()),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                AppError::Overloaded("o".into()),
                StatusCode::TOO_MANY_REQUESTS,
            ),
            (AppError::Upstream("up".into()), StatusCode::BAD_GATEWAY),
            (AppError::UpstreamTimeout, StatusCode::GATEWAY_TIMEOUT),
            (
                AppError::Processing("pr".into()),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                AppError::Internal("in".into()),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        ];
        for (err, expected) in cases {
            assert_eq!(err.status_code(), expected);
            assert_eq!(err.into_response().status(), expected);
        }
    }
}
