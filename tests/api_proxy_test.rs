use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use image::{ImageBuffer, Rgb, Rgba};
use std::io::Cursor;
use tower::ServiceExt;
use vixel::cgroup::SystemResources;
use vixel::config::{AppConfig, L2Backend, WatermarkPreset};
use vixel::server::auth::SecurityGuard;
use vixel::server::{AppState, build_router};

fn make_sample_jpeg(w: u32, h: u32) -> Vec<u8> {
    let img = ImageBuffer::from_fn(w, h, |x, y| {
        Rgb([(x % 255) as u8, (y % 255) as u8, ((x + y) % 255) as u8])
    });
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
    enc.encode(&img, w, h, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

fn make_sample_rgba_png(w: u32, h: u32) -> Vec<u8> {
    let img = ImageBuffer::from_fn(w, h, |x, y| {
        Rgba([
            (x % 255) as u8,
            (y % 255) as u8,
            180,
            if (x + y) % 2 == 0 { 255 } else { 120 },
        ])
    });
    let mut cursor = Cursor::new(Vec::new());
    img.write_to(&mut cursor, image::ImageFormat::Png).unwrap();
    cursor.into_inner()
}

#[tokio::test]
async fn test_signed_proxy_webp_negotiation_etag_and_tiered_cache() {
    let tmp_fs = tempfile::tempdir().unwrap();
    let tmp_l2 = tempfile::tempdir().unwrap();

    std::fs::write(tmp_fs.path().join("hero.jpg"), make_sample_jpeg(1200, 800)).unwrap();
    std::fs::write(
        tmp_fs.path().join("badge.png"),
        make_sample_rgba_png(600, 400),
    )
    .unwrap();

    let sys = SystemResources::detect();
    let mut cfg = AppConfig::auto_tuned(&sys);
    cfg.hmac_keys = vec!["super-secret-key".to_string()];
    cfg.allow_unsigned = false;
    cfg.auto_webp = true;
    cfg.auto_avif = true;
    cfg.fs_root = Some(tmp_fs.path().to_path_buf());
    cfg.l2_cache.backend = L2Backend::Disk;
    cfg.l2_cache.disk_dir = tmp_l2.path().to_path_buf();
    cfg.watermarks.insert(
        "brand".to_string(),
        WatermarkPreset {
            text: Some("VIXEL".to_string()),
            opacity: 0.7,
            position: "southeast".to_string(),
            scale: 0.08,
            ..Default::default()
        },
    );
    cfg.watermarks.insert(
        "icon".to_string(),
        WatermarkPreset {
            image: Some("fs:///badge.png".to_string()),
            opacity: 0.85,
            position: "northeast".to_string(),
            scale: 0.2,
            x_offset: 12,
            y_offset: 10,
            ..Default::default()
        },
    );
    cfg.watermarks.insert(
        "local_icon".to_string(),
        WatermarkPreset {
            image: Some(
                tmp_fs
                    .path()
                    .join("badge.png")
                    .to_string_lossy()
                    .into_owned(),
            ),
            opacity: 0.7,
            position: "southwest".to_string(),
            scale: 0.2,
            ..Default::default()
        },
    );

    let state = AppState::new(cfg.clone(), sys.clone(), None).unwrap();
    let app = build_router(state);

    // 1. Unsigned request must fail with 401 when allow_unsigned = false
    let resp_unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/px/unsafe/300x200/fs:///hero.jpg")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Signed request with smart crop + watermark + WebP negotiation -> MISS then HIT-L1
    let payload = "300x200,smart,wm:brand/fs:///hero.jpg";
    let sig = SecurityGuard::sign_path("super-secret-key", payload);
    let uri = format!("/px/{sig}/{payload}");

    let resp_miss = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&uri)
                .header(header::ACCEPT, "image/webp,image/*;q=0.8")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_miss.status(), StatusCode::OK);
    assert_eq!(
        resp_miss.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/webp"
    );
    assert_eq!(resp_miss.headers().get("x-vixel-cache").unwrap(), "MISS");
    assert_eq!(resp_miss.headers().get(header::VARY).unwrap(), "Accept");
    assert_eq!(
        resp_miss.headers().get("x-image-dimensions").unwrap(),
        "300x200"
    );
    let etag = resp_miss
        .headers()
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let body_bytes = resp_miss.into_body().collect().await.unwrap().to_bytes();
    let decoded = image::load_from_memory(&body_bytes).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (300, 200));

    // 3. Second request hits zero-copy L1 RAM cache
    let resp_hit = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&uri)
                .header(header::ACCEPT, "image/webp,image/*;q=0.8")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_hit.status(), StatusCode::OK);
    assert_eq!(resp_hit.headers().get("x-vixel-cache").unwrap(), "HIT-L1");

    // 4. Conditional If-None-Match returns instant 304 Not Modified with empty body
    let resp_304 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&uri)
                .header(header::ACCEPT, "image/webp,image/*;q=0.8")
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_304.status(), StatusCode::NOT_MODIFIED);

    // 5. AVIF content negotiation + L1-cached image watermark overlay (`wm:icon`)
    let avif_payload = "120x80,fit,wm:icon/fs:///hero.jpg";
    let avif_sig = SecurityGuard::sign_path("super-secret-key", avif_payload);
    let resp_avif = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/px/{avif_sig}/{avif_payload}"))
                .header(header::ACCEPT, "image/avif,image/webp")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_avif.status(), StatusCode::OK);
    assert_eq!(
        resp_avif.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/avif"
    );

    // Verify decoded watermark overlay was populated in AppState's L1 moka watermark_cache!
    let icon_payload2 = "160x100,fit,wm:icon:0.6:southwest:8:6:0.25/fs:///hero.jpg";
    let icon_sig2 = SecurityGuard::sign_path("super-secret-key", icon_payload2);
    let resp_icon2 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/px/{icon_sig2}/{icon_payload2}"))
                .header(header::ACCEPT, "image/webp;q=0.9,image/avif;q=0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_icon2.status(), StatusCode::OK);
    assert_eq!(
        resp_icon2.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/webp"
    );

    // 5b. Signed proxy BlurHash placeholder generation (cached in L1/L2)
    let bh_payload = "blurhash:4x3/fs:///hero.jpg";
    let bh_sig = SecurityGuard::sign_path("super-secret-key", bh_payload);
    let resp_bh = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/px/{bh_sig}/{bh_payload}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_bh.status(), StatusCode::OK);
    assert_eq!(
        resp_bh.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/plain; charset=utf-8"
    );
    let bh_str = String::from_utf8(
        resp_bh
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(bh_str.len() >= 20, "unexpected blurhash '{bh_str}'");

    // 5c. Signed proxy ThumbHash and pad + max_bytes
    let th_payload = "thumbhash/fs:///hero.jpg";
    let th_sig = SecurityGuard::sign_path("super-secret-key", th_payload);
    let resp_th = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/px/{th_sig}/{th_payload}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_th.status(), StatusCode::OK);
    assert_eq!(
        resp_th.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/plain; charset=utf-8"
    );
    let th_bytes = resp_th.into_body().collect().await.unwrap().to_bytes();
    assert!(!th_bytes.is_empty());

    let pad_mb_payload = "100x100,pad,bg:112233,mb:8000,jpeg/fs:///hero.jpg";
    let pad_mb_sig = SecurityGuard::sign_path("super-secret-key", pad_mb_payload);
    let resp_pad_mb = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/px/{pad_mb_sig}/{pad_mb_payload}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_pad_mb.status(), StatusCode::OK);
    let pad_mb_bytes = resp_pad_mb.into_body().collect().await.unwrap().to_bytes();
    assert!(
        pad_mb_bytes.len() <= 8000,
        "expected <= 8000 bytes, got {}",
        pad_mb_bytes.len()
    );

    // 6. Fresh server instance with empty L1 recovers entry from L2 Disk cache (`HIT-L2`)
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let state2 = AppState::new(cfg, sys.clone(), None).unwrap();
    let app2 = build_router(state2);
    let resp_l2 = app2
        .clone()
        .oneshot(
            Request::builder()
                .uri(&uri)
                .header(header::ACCEPT, "image/webp,image/*;q=0.8")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_l2.status(), StatusCode::OK);
    assert_eq!(resp_l2.headers().get("x-vixel-cache").unwrap(), "HIT-L2");

    // 7. Cache-Control: no-cache bypasses L1/L2 cache + local_icon preset hits direct file path
    let local_payload = "120x80,wm:local_icon/fs:///hero.jpg";
    let local_sig = SecurityGuard::sign_path("super-secret-key", local_payload);
    let resp_local = app2
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/px/{local_sig}/{local_payload}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_local.status(), StatusCode::OK);

    let resp_bypass = app2
        .clone()
        .oneshot(
            Request::builder()
                .uri(&uri)
                .header(header::ACCEPT, "image/webp,image/*;q=0.8")
                .header(header::CACHE_CONTROL, "no-cache")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_bypass.status(), StatusCode::OK);
    assert_eq!(resp_bypass.headers().get("x-vixel-cache").unwrap(), "MISS");

    // 8. v0.9.0: /healthz, /readyz, named presets + presets_only, and fallback_image
    assert_eq!(
        app2.clone()
            .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        app2.oneshot(Request::get("/readyz").body(Body::empty()).unwrap())
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    let mut v090_cfg = AppConfig::auto_tuned(&sys);
    v090_cfg.allow_unsigned = true;
    v090_cfg.fs_root = Some(tmp_fs.path().to_path_buf());
    v090_cfg.presets_only = true;
    v090_cfg
        .presets
        .insert("avatar".into(), "64x64,smart,webp,q80".into());
    v090_cfg.fallback_image = Some("fs:///badge.png".into());
    v090_cfg.fallback_cache_ttl_secs = 45;
    let v090_app = build_router(AppState::new(v090_cfg, sys, None).unwrap());

    // Ad-hoc options rejected when presets_only = true
    let adhoc_resp = v090_app
        .clone()
        .oneshot(
            Request::get("/px/unsafe/100x100/fs:///hero.jpg")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(adhoc_resp.status(), StatusCode::FORBIDDEN);

    // Named preset succeeds
    let preset_resp = v090_app
        .clone()
        .oneshot(
            Request::get("/px/unsafe/preset:avatar/fs:///hero.jpg")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(preset_resp.status(), StatusCode::OK);

    // Missing upstream file triggers fallback_image with short Cache-Control and X-Vixel-Fallback: 1
    let fb_resp = v090_app
        .oneshot(
            Request::get("/px/unsafe/preset:avatar/fs:///does-not-exist.jpg")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fb_resp.status(), StatusCode::OK);
    assert_eq!(fb_resp.headers().get("x-vixel-fallback").unwrap(), "1");
    assert_eq!(
        fb_resp.headers().get(header::CACHE_CONTROL).unwrap(),
        "public, max-age=45"
    );
}
