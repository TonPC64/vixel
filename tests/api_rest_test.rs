use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use bytes::Bytes;
use http_body_util::BodyExt;
use image::{ImageBuffer, Rgb};
use std::process::Command;
use tower::ServiceExt;
use vixel::cgroup::SystemResources;
use vixel::config::AppConfig;
use vixel::engine::decode::{decode_pixels, sniff_header};
use vixel::error::AppError;
use vixel::server::{AppState, build_router};

fn make_jpeg(w: u32, h: u32) -> Vec<u8> {
    let img = ImageBuffer::from_fn(w, h, |x, y| {
        Rgb([((x * 3) % 255) as u8, ((y * 5) % 255) as u8, 128])
    });
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
    enc.encode(&img, w, h, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

#[tokio::test]
async fn test_heif_metadata_and_conversion() {
    // Six tiles show red above blue after the container's 90° clockwise rotation.
    let sample = include_bytes!("fixtures/rotated-grid.heic");
    let mut heif = sample.to_vec();
    heif[8..12].copy_from_slice(b"mif1");
    let meta = sniff_header(&heif, 320, 192 * 320).unwrap();
    assert!(matches!(
        sniff_header(&heif, 319, 192 * 320),
        Err(AppError::ImageBomb(_))
    ));
    assert!(matches!(
        sniff_header(&heif, 320, 192 * 320 - 1),
        Err(AppError::ImageBomb(_))
    ));
    assert!(matches!(
        decode_pixels(&heif, &meta, None, 64 * 1024),
        Err(AppError::ImageBomb(_))
    ));

    let sys = SystemResources::detect();
    let mut cfg = AppConfig::auto_tuned(&sys);
    cfg.auto_webp = false;
    let app = build_router(AppState::new(cfg, sys, None).unwrap());
    let inspect = app
        .clone()
        .oneshot(Request::post("/info").body(Body::from(heif)).unwrap())
        .await
        .unwrap();
    assert_eq!(inspect.status(), StatusCode::OK);
    let info: serde_json::Value =
        serde_json::from_slice(&inspect.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(info["type"], "heif");
    assert_eq!(info["width"], 192);
    assert_eq!(info["height"], 320);
    assert_eq!(info["orientation"], 1);

    let resized = app
        .oneshot(
            Request::post("/fit?width=200&height=200")
                .header(header::CONTENT_TYPE, "image/heic")
                .body(Body::from(Bytes::from_static(sample)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resized.status(), StatusCode::OK);
    assert_eq!(resized.headers()[header::CONTENT_TYPE], "image/jpeg");
    let image = image::load_from_memory(&resized.into_body().collect().await.unwrap().to_bytes())
        .unwrap()
        .to_rgb8();
    assert_eq!(image.dimensions(), (120, 200));
    let [r, _, b] = image.get_pixel(60, 50).0;
    assert!(r > 220 && b < 30);
    let [r, _, b] = image.get_pixel(60, 150).0;
    assert!(b > 220 && r < 30);
}

#[tokio::test]
async fn test_rest_upload_multipart_pipeline_and_info() {
    let sys = SystemResources::detect();
    let mut cfg = AppConfig::auto_tuned(&sys);
    cfg.api_keys = vec!["my-service-token".to_string()];
    cfg.auto_webp = false;

    let state = AppState::new(cfg, sys, None).unwrap();
    let app = build_router(state);

    let sample = make_jpeg(800, 600);

    // 1. Missing API key rejected
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/resize?width=200&height=150")
                .body(Body::from(sample.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. POST /info header inspection returns fast accurate JSON
    let info_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/info")
                .header("x-api-key", "my-service-token")
                .body(Body::from(sample.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(info_resp.status(), StatusCode::OK);
    let info_json: serde_json::Value =
        serde_json::from_slice(&info_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(info_json["width"], 800);
    assert_eq!(info_json["height"], 600);
    assert_eq!(info_json["type"], "jpeg");
    assert_eq!(info_json["channels"], 3);
    assert_eq!(info_json["hasAlpha"], false);

    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("sample.jpg");
    std::fs::write(&input, &sample).unwrap();
    let cli_info = Command::new(env!("CARGO_BIN_EXE_vixel"))
        .args(["img", "info"])
        .arg(input)
        .output()
        .unwrap();
    assert!(cli_info.status.success(), "{:?}", cli_info);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&cli_info.stdout).unwrap(),
        info_json
    );

    // 3. POST /crop via multipart/form-data
    let boundary = "----VixelBoundary98765";
    let mut mp_body = Vec::new();
    mp_body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"pic.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n"
        )
        .as_bytes(),
    );
    mp_body.extend_from_slice(&sample);
    mp_body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let mp_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/crop?width=250&height=250&type=png")
                .header("x-api-key", "my-service-token")
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(mp_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mp_resp.status(), StatusCode::OK);
    assert_eq!(
        mp_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/png"
    );
    let mp_img =
        image::load_from_memory(&mp_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!((mp_img.width(), mp_img.height()), (250, 250));

    // 4. POST /pipeline (extract -> resize -> rotate 90 -> grayscale -> watermark -> webp)
    let ops_json = serde_json::json!([
        {"operation": "extract", "params": {"left": 50, "top": 50, "areawidth": 600, "areaheight": 400}},
        {"operation": "resize", "params": {"width": 300, "height": 200}},
        {"operation": "rotate", "params": {"rotate": 90}},
        {"operation": "grayscale"},
        {"operation": "watermark", "params": {"text": "VIXEL", "opacity": 0.8}},
        {"operation": "convert", "params": {"type": "webp"}}
    ])
    .to_string();
    let encoded_ops: String = url::form_urlencoded::byte_serialize(ops_json.as_bytes()).collect();

    let pipe_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/pipeline?operations={encoded_ops}"))
                .header("x-api-key", "my-service-token")
                .body(Body::from(sample))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pipe_resp.status(), StatusCode::OK);
    assert_eq!(
        pipe_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/webp"
    );
    // 300x200 rotated 90 degrees -> 200x300!
    let pipe_img =
        image::load_from_memory(&pipe_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!((pipe_img.width(), pipe_img.height()), (200, 300));

    // 5. GET /health telemetry check
    let health_resp = app
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_display_p3_icc_conversion_and_metadata_preservation() {
    let p3_icc = moxcms::ColorProfile::new_display_p3().encode().unwrap();

    // Minimal LE TIFF EXIF with Orientation (0x0112) = 6 (90° CW)
    let exif_tiff = vec![
        b'I', b'I', 0x2A, 0x00, // LE TIFF header
        0x08, 0x00, 0x00, 0x00, // IFD0 offset = 8
        0x01, 0x00, // 1 entry
        0x12, 0x01, // Tag 0x0112 (Orientation)
        0x03, 0x00, // SHORT
        0x01, 0x00, 0x00, 0x00, // Count 1
        0x06, 0x00, 0x00, 0x00, // Value = 6
        0x00, 0x00, 0x00, 0x00, // Next IFD = 0
    ];
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend_from_slice(&exif_tiff);

    // 64x48 solid Display P3 vivid red (230, 55, 45); after EXIF orientation=6 -> 48x64
    let (w, h) = (64u16, 48u16);
    let raw_p3: Vec<u8> = [230u8, 55, 45].repeat(usize::from(w) * usize::from(h));
    let mut p3_jpeg = Vec::new();
    let mut enc = jpeg_encoder::Encoder::new(&mut p3_jpeg, 95);
    enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_1_1);
    enc.add_icc_profile(&p3_icc).unwrap();
    enc.add_app_segment(1, app1).unwrap();
    enc.encode(&raw_p3, w, h, jpeg_encoder::ColorType::Rgb)
        .unwrap();

    let sys = SystemResources::detect();
    let mut cfg = AppConfig::auto_tuned(&sys);
    cfg.auto_webp = false;
    cfg.auto_avif = false;
    let app = build_router(AppState::new(cfg, sys, None).unwrap());

    // 1. /info detects Display P3 ("p3") and EXIF orientation 6
    let info_resp = app
        .clone()
        .oneshot(
            Request::post("/info")
                .body(Body::from(p3_jpeg.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(info_resp.status(), StatusCode::OK);
    let info: serde_json::Value =
        serde_json::from_slice(&info_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(info["space"], "p3");
    assert_eq!(info["orientation"], 6);

    // 2. Default stripmeta=true converts P3 -> sRGB, applies EXIF orientation (48x64 -> 24x32), and strips EXIF/ICC
    let stripped_resp = app
        .clone()
        .oneshot(
            Request::post("/resize?width=24&height=32&type=png&quality=95")
                .body(Body::from(p3_jpeg.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stripped_resp.status(), StatusCode::OK);
    let stripped_bytes = stripped_resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    let stripped_img = image::load_from_memory(&stripped_bytes).unwrap().to_rgb8();
    assert_eq!(stripped_img.dimensions(), (24, 32));
    let px = stripped_img.get_pixel(12, 16).0;
    // Display P3 (230, 55, 45) expands to vivid sRGB red (R > 240, G < 40)
    assert!(
        px[0] > 240 && px[1] < 40,
        "expected P3->sRGB conversion, got {px:?}"
    );

    // 3. stripmeta=false embeds sRGB ICC and preserves EXIF with Orientation reset to 1
    let kept_resp = app
        .clone()
        .oneshot(
            Request::post("/resize?width=24&height=32&type=jpeg&quality=95&stripmeta=false")
                .body(Body::from(p3_jpeg))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(kept_resp.status(), StatusCode::OK);
    let kept_bytes = kept_resp.into_body().collect().await.unwrap().to_bytes();
    let kept_meta = sniff_header(&kept_bytes, 1024, 1_000_000).unwrap();
    assert_eq!((kept_meta.width, kept_meta.height), (24, 32));
    assert_eq!(kept_meta.space, "srgb");
    assert_eq!(kept_meta.orientation, 1);
    assert!(
        kept_bytes.windows(12).any(|w| w == b"ICC_PROFILE\0"),
        "expected embedded sRGB ICC profile when stripmeta=false"
    );
    assert!(
        kept_bytes.windows(6).any(|w| w == b"Exif\0\0"),
        "expected preserved EXIF segment when stripmeta=false"
    );

    // 4. /info?blurhash=true returns inline BlurHash string
    let bh_info_resp = app
        .clone()
        .oneshot(
            Request::post("/info?blurhash=true")
                .body(Body::from(make_jpeg(320, 240)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bh_info_resp.status(), StatusCode::OK);
    let bh_info: serde_json::Value =
        serde_json::from_slice(&bh_info_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    let bh_str = bh_info["blurhash"].as_str().unwrap();
    assert!(bh_str.len() >= 20, "unexpected blurhash '{bh_str}'");

    // 5. Sandboxed SVG rasterization (/info + /resize with enlarge -> WebP)
    let svg_payload = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 32">
        <rect width="64" height="32" fill="rgb(10, 140, 230)"/>
        <image href="file:///etc/passwd" width="10" height="10"/>
    </svg>"#;
    let svg_info_resp = app
        .clone()
        .oneshot(
            Request::post("/info")
                .body(Body::from(Bytes::from_static(svg_payload)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(svg_info_resp.status(), StatusCode::OK);
    let svg_info: serde_json::Value = serde_json::from_slice(
        &svg_info_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert_eq!(svg_info["type"], "svg");
    assert_eq!(svg_info["width"], 64);
    assert_eq!(svg_info["height"], 32);

    let svg_webp_resp = app
        .oneshot(
            Request::post("/resize?width=256&height=128&enlarge=true&type=webp")
                .body(Body::from(Bytes::from_static(svg_payload)))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(svg_webp_resp.status(), StatusCode::OK);
    assert_eq!(
        svg_webp_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/webp"
    );
    let svg_img = image::load_from_memory(
        &svg_webp_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert_eq!((svg_img.width(), svg_img.height()), (256, 128));
}

#[tokio::test]
async fn test_v080_thumbhash_trim_pad_palette_max_bytes_and_openapi() {
    let sys = SystemResources::detect();
    let mut cfg = AppConfig::auto_tuned(&sys);
    cfg.auto_webp = false;
    cfg.auto_avif = false;
    let app = build_router(AppState::new(cfg, sys, None).unwrap());

    // Build a 120x80 PNG with a 20px solid white border around a 80x40 blue center
    let mut bordered_png = Vec::new();
    let mut img = image::RgbaImage::from_pixel(120, 80, image::Rgba([255, 255, 255, 255]));
    for y in 20..60 {
        for x in 20..100 {
            img.put_pixel(x, y, image::Rgba([20, 120, 220, 255]));
        }
    }
    image::DynamicImage::ImageRgba8(img)
        .write_to(
            &mut std::io::Cursor::new(&mut bordered_png),
            image::ImageFormat::Png,
        )
        .unwrap();

    // 1. /info?thumbhash=true and POST /thumbhash
    let info_resp = app
        .clone()
        .oneshot(
            Request::post("/info?thumbhash=true")
                .body(Body::from(bordered_png.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(info_resp.status(), StatusCode::OK);
    let info: serde_json::Value =
        serde_json::from_slice(&info_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let th_info = info["thumbhash"].as_str().unwrap();
    assert!(!th_info.is_empty());

    let th_resp = app
        .clone()
        .oneshot(
            Request::post("/thumbhash")
                .body(Body::from(bordered_png.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(th_resp.status(), StatusCode::OK);
    assert_eq!(
        th_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/plain; charset=utf-8"
    );
    let th_body = String::from_utf8(
        th_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert_eq!(th_body, th_info);

    // 2. fit=pad with bg=112233 produces 60x60 letterboxed PNG with #112233 border
    let pad_resp = app
        .clone()
        .oneshot(
            Request::post("/resize?fit=pad&width=60&height=60&bg=112233&type=png")
                .body(Body::from(bordered_png.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pad_resp.status(), StatusCode::OK);
    let pad_bytes = pad_resp.into_body().collect().await.unwrap().to_bytes();
    let pad_img = image::load_from_memory(&pad_bytes).unwrap().to_rgb8();
    assert_eq!(pad_img.dimensions(), (60, 60));
    assert_eq!(pad_img.get_pixel(0, 0).0, [0x11, 0x22, 0x33]);

    // 3. /pipeline with trim strips the 20px white border (120x80 -> 80x40)
    let ops = serde_json::json!([
        {"operation": "trim", "params": {"trim": 10}},
        {"operation": "convert", "params": {"type": "png"}}
    ])
    .to_string();
    let trim_uri = format!(
        "/pipeline?operations={}",
        url::form_urlencoded::byte_serialize(ops.as_bytes()).collect::<String>()
    );
    let trim_resp = app
        .clone()
        .oneshot(
            Request::post(&trim_uri)
                .body(Body::from(bordered_png))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(trim_resp.status(), StatusCode::OK);
    let trim_img =
        image::load_from_memory(&trim_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!((trim_img.width(), trim_img.height()), (80, 40));

    // 4. png_quantize=true writes indexed PLTE PNG and max_bytes caps JPEG output size
    let photo = make_jpeg(320, 240);
    let quant_resp = app
        .clone()
        .oneshot(
            Request::post("/convert?type=png&png_quantize=true")
                .body(Body::from(photo.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(quant_resp.status(), StatusCode::OK);
    let quant_bytes = quant_resp.into_body().collect().await.unwrap().to_bytes();
    assert!(
        quant_bytes.windows(4).any(|w| w == b"PLTE"),
        "expected PLTE chunk in quantized PNG"
    );

    let mb_resp = app
        .clone()
        .oneshot(
            Request::post("/convert?type=jpeg&max_bytes=12000")
                .body(Body::from(photo))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mb_resp.status(), StatusCode::OK);
    let mb_bytes = mb_resp.into_body().collect().await.unwrap().to_bytes();
    assert!(
        mb_bytes.len() <= 12000,
        "expected JPEG <= 12000 bytes, got {}",
        mb_bytes.len()
    );

    // 5. GET /openapi.json serves live OpenAPI 3.1 document including /thumbhash
    let spec_resp = app
        .oneshot(Request::get("/openapi.json").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(spec_resp.status(), StatusCode::OK);
    let spec: serde_json::Value =
        serde_json::from_slice(&spec_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(spec["paths"]["/thumbhash"].is_object());
}

#[tokio::test]
async fn test_all_rest_transform_and_system_endpoints() {
    let sys = SystemResources::detect();
    let mut cfg = AppConfig::auto_tuned(&sys);
    cfg.auto_webp = false;
    cfg.auto_avif = false;
    let app = build_router(AppState::new(cfg.clone(), sys.clone(), None).unwrap());
    let photo = make_jpeg(160, 120);

    // System endpoints: /, /health, /metrics
    let root_resp = app
        .clone()
        .oneshot(Request::get("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(root_resp.status(), StatusCode::OK);
    let health_resp = app
        .clone()
        .oneshot(Request::get("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
    let metrics_resp = app
        .clone()
        .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(metrics_resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // Every single-action REST endpoint
    for uri in [
        "/fit?width=80&height=80&type=jpeg",
        "/enlarge?width=200&height=150&type=jpeg",
        "/crop?width=80&height=80&gravity=north&type=jpeg",
        "/smartcrop?width=80&height=80&type=jpeg",
        "/extract?left=10&top=10&areawidth=60&areaheight=40&type=png",
        "/thumbnail?width=64&height=64&type=webp",
        "/rotate?rotate=90&type=jpeg",
        "/autorotate?type=jpeg",
        "/flip?type=jpeg",
        "/flop?type=jpeg",
        "/blur?sigma=1.5&type=jpeg",
        "/sharpen?sigma=1.2&type=jpeg",
        "/grayscale?type=png",
        "/watermark?text=VIXEL&opacity=0.6&rgb=255,255,255&type=jpeg",
        "/blurhash",
    ] {
        let resp = app
            .clone()
            .oneshot(Request::post(uri).body(Body::from(photo.clone())).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "failed on {uri}");
    }

    // Bad parameter returns 400 Bad Request
    let bad_resp = app
        .oneshot(
            Request::post("/rotate?rotate=45")
                .body(Body::from(photo.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_resp.status(), StatusCode::BAD_REQUEST);

    // Protected server rejects missing API key with 401 and accepts x-api-key
    let mut auth_cfg = cfg;
    auth_cfg.api_keys = vec!["secret-key".into()];
    let auth_app = build_router(AppState::new(auth_cfg, sys, None).unwrap());
    let unauth = auth_app
        .clone()
        .oneshot(
            Request::post("/info")
                .body(Body::from(photo.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    let authed = auth_app
        .oneshot(
            Request::post("/info")
                .header("x-api-key", "secret-key")
                .body(Body::from(photo.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(authed.status(), StatusCode::OK);

    // 6. GET /resize?url=... & GET /info?url=... against local origin + /watermarkimage?preset=badge
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let served_jpg = photo.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let body = served_jpg.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: image/jpeg\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            });
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let badge_path = dir.path().join("badge.png");
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        16,
        16,
        image::Rgba([220, 40, 20, 200]),
    ))
    .save(&badge_path)
    .unwrap();

    let mut wm_cfg = AppConfig::auto_tuned(&SystemResources::detect());
    wm_cfg.allow_private_ips = true;
    wm_cfg.auto_webp = false;
    wm_cfg.auto_avif = false;
    wm_cfg.watermarks.insert(
        "badge".into(),
        vixel::config::WatermarkPreset {
            image: Some(badge_path.to_str().unwrap().to_string()),
            opacity: 0.7,
            position: "southeast".into(),
            scale: 0.25,
            ..Default::default()
        },
    );
    let wm_app = build_router(AppState::new(wm_cfg, SystemResources::detect(), None).unwrap());

    let get_resize = wm_app
        .clone()
        .oneshot(
            Request::get(format!(
                "/resize?url=http://{addr}/pic.jpg&width=80&height=60&type=webp"
            ))
            .body(Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_resize.status(), StatusCode::OK);

    let get_info = wm_app
        .clone()
        .oneshot(
            Request::get(format!("/info?url=http://{addr}/pic.jpg"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_info.status(), StatusCode::OK);

    let wm_img_resp = wm_app
        .clone()
        .oneshot(
            Request::post("/watermarkimage?preset=badge&type=png")
                .body(Body::from(photo.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wm_img_resp.status(), StatusCode::OK);

    // REST error responses
    let bad_pipe = wm_app
        .clone()
        .oneshot(
            Request::post("/pipeline?operations=not-json")
                .body(Body::from(photo.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_pipe.status(), StatusCode::BAD_REQUEST);

    let bad_wm = wm_app
        .clone()
        .oneshot(
            Request::post("/watermarkimage")
                .body(Body::from(photo))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_wm.status(), StatusCode::BAD_REQUEST);

    // 304 Not Modified on GET /resize with matching ETag
    let etag = get_resize
        .headers()
        .get(axum::http::header::ETAG)
        .unwrap()
        .clone();
    let get_304 = wm_app
        .clone()
        .oneshot(
            Request::get(format!(
                "/resize?url=http://{addr}/pic.jpg&width=80&height=60&type=webp"
            ))
            .header(axum::http::header::IF_NONE_MATCH, etag)
            .body(Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_304.status(), StatusCode::NOT_MODIFIED);

    let metrics_resp = wm_app
        .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert!(
        metrics_resp.status() == StatusCode::OK
            || metrics_resp.status() == StatusCode::SERVICE_UNAVAILABLE
    );
}
