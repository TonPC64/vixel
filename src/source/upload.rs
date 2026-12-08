use crate::error::AppError;
use axum::extract::Multipart;
use bytes::{Bytes, BytesMut};
use http::HeaderMap;

pub async fn extract_upload_bytes(
    headers: &HeaderMap,
    raw_body: Bytes,
    max_src_bytes: usize,
) -> Result<Bytes, AppError> {
    if raw_body.is_empty() {
        return Err(AppError::BadRequest(
            "missing image payload in POST body or query source".into(),
        ));
    }
    if raw_body.len() > max_src_bytes {
        return Err(AppError::PayloadTooLarge(format!(
            "upload body length {} exceeds max_src_bytes {max_src_bytes}",
            raw_body.len()
        )));
    }

    let content_type = headers
        .get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    if content_type.starts_with("multipart/form-data") {
        // Parse multipart via axum/multer by reconstructing a Body request
        use axum::extract::FromRequest;
        let req = axum::http::Request::builder()
            .header(http::header::CONTENT_TYPE, content_type)
            .body(axum::body::Body::from(raw_body))
            .map_err(|e| AppError::BadRequest(format!("invalid multipart request: {e}")))?;

        let mut multipart = Multipart::from_request(req, &())
            .await
            .map_err(|e| AppError::BadRequest(format!("multipart parse error: {e}")))?;

        while let Some(mut field) = multipart
            .next_field()
            .await
            .map_err(|e| AppError::BadRequest(format!("multipart field error: {e}")))?
        {
            let name = field.name().unwrap_or("").to_ascii_lowercase();
            if matches!(name.as_str(), "file" | "image" | "input" | "")
                || field
                    .content_type()
                    .is_some_and(|ct| ct.starts_with("image/"))
            {
                let mut buf = BytesMut::with_capacity(64 * 1024);
                while let Some(chunk) = field
                    .chunk()
                    .await
                    .map_err(|e| AppError::BadRequest(format!("multipart chunk error: {e}")))?
                {
                    if buf.len() + chunk.len() > max_src_bytes {
                        return Err(AppError::PayloadTooLarge(format!(
                            "multipart image exceeds max_src_bytes {max_src_bytes}"
                        )));
                    }
                    buf.extend_from_slice(&chunk);
                }
                if !buf.is_empty() {
                    return Ok(buf.freeze());
                }
            }
        }
        return Err(AppError::BadRequest(
            "no image field ('file' or 'image') found in multipart/form-data".into(),
        ));
    }

    Ok(raw_body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_extract_upload_bytes_validation_and_multipart_errors() {
        let headers = HeaderMap::new();
        assert!(matches!(
            extract_upload_bytes(&headers, Bytes::new(), 1024).await,
            Err(AppError::BadRequest(_))
        ));
        assert!(matches!(
            extract_upload_bytes(&headers, Bytes::from_static(b"12345"), 4).await,
            Err(AppError::PayloadTooLarge(_))
        ));
        assert_eq!(
            extract_upload_bytes(&headers, Bytes::from_static(b"ok"), 16)
                .await
                .unwrap()
                .as_ref(),
            b"ok"
        );

        let mut mp_headers = HeaderMap::new();
        mp_headers.insert(
            http::header::CONTENT_TYPE,
            "multipart/form-data; boundary=BOUND".parse().unwrap(),
        );
        let no_image_mp =
            b"--BOUND\r\nContent-Disposition: form-data; name=\"other\"\r\n\r\nhi\r\n--BOUND--\r\n";
        assert!(matches!(
            extract_upload_bytes(&mp_headers, Bytes::from_static(no_image_mp), 1024).await,
            Err(AppError::BadRequest(_))
        ));

        let valid_mp = b"--BOUND\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.png\"\r\nContent-Type: image/png\r\n\r\nPNGDATA\r\n--BOUND--\r\n";
        assert_eq!(
            extract_upload_bytes(&mp_headers, Bytes::from_static(valid_mp), 1024)
                .await
                .unwrap()
                .as_ref(),
            b"PNGDATA"
        );
    }
}
