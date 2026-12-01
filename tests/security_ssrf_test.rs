use axum::body::Body;
use axum::http::{Request, StatusCode};
use image::{ImageBuffer, Rgb};
use tower::ServiceExt;
use vixel::cgroup::SystemResources;
use vixel::config::AppConfig;
use vixel::server::{AppState, build_router};

#[tokio::test]
async fn test_ssrf_private_ips_host_allowlist_traversal_and_bomb_guard() {
    let tmp_fs = tempfile::tempdir().unwrap();
    let sys = SystemResources::detect();
    let mut cfg = AppConfig::auto_tuned(&sys);
    cfg.allow_unsigned = true;
    cfg.allow_private_ips = false;
    cfg.allowed_hosts = vec!["*.trusted-cdn.example".to_string()];
    cfg.fs_root = Some(tmp_fs.path().to_path_buf());
    cfg.max_src_dimension = 512;

    let state = AppState::new(cfg, sys, None).unwrap();
    let app = build_router(state);

    // 1. Non-allowlisted external domain blocked (403)
    for bad_url in [
        "/px/unsafe/100x100/https://evil.attacker.org/a.jpg",
        "/px/unsafe/100x100/http://127.0.0.1:8080/health",
        "/px/unsafe/100x100/http://169.254.169.254/latest/meta-data/",
        "/px/unsafe/100x100/http://10.0.0.5/internal.jpg",
    ] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(bad_url).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "expected 403 for {bad_url}"
        );
    }

    // 2. Also verify literal SSRF block even when allowed_hosts is open (`*`)
    let sys2 = SystemResources::detect();
    let mut cfg2 = AppConfig::auto_tuned(&sys2);
    cfg2.allow_private_ips = false;
    cfg2.fs_root = Some(tmp_fs.path().to_path_buf());
    cfg2.max_src_dimension = 512;
    let app2 = build_router(AppState::new(cfg2, sys2, None).unwrap());

    for ssrf_url in [
        "/px/unsafe/100x100/http://127.0.0.1/img.jpg",
        "/px/unsafe/100x100/http://169.254.169.254/latest/meta-data/",
        "/px/unsafe/100x100/http://[::ffff:127.0.0.1]/img.jpg",
        "/px/unsafe/100x100/http://192.168.1.1/router.png",
    ] {
        let resp = app2
            .clone()
            .oneshot(
                Request::builder()
                    .uri(ssrf_url)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "expected SSRF 403 for {ssrf_url}"
        );
    }

    // 3. Filesystem traversal (`..`) rejected with 403
    let trav_resp = app2
        .clone()
        .oneshot(
            Request::builder()
                .uri("/resize?width=100&file=../../etc/passwd")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(trav_resp.status(), StatusCode::FORBIDDEN);

    // 4. Image bomb exceeding max_src_dimension=512 rejected at header sniff with 422
    let bomb_img = ImageBuffer::from_fn(800, 800, |_, _| Rgb([200u8, 100, 50]));
    let mut bomb_jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bomb_jpeg, 80)
        .encode(&bomb_img, 800, 800, image::ExtendedColorType::Rgb8)
        .unwrap();

    let bomb_resp = app2
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/resize?width=100&height=100")
                .body(Body::from(bomb_jpeg))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bomb_resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}
