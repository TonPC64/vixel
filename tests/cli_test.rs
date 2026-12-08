use std::process::Command;

#[test]
fn test_vixel_cli_img_info_and_process_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let input_path = dir.path().join("input.png");

    // 120x80 PNG with 16px white border around blue center
    let mut img = image::RgbaImage::from_pixel(120, 80, image::Rgba([255, 255, 255, 255]));
    for y in 16..64 {
        for x in 16..104 {
            img.put_pixel(x, y, image::Rgba([30, 110, 220, 255]));
        }
    }
    image::DynamicImage::ImageRgba8(img)
        .save(&input_path)
        .unwrap();

    let vixel_bin = env!("CARGO_BIN_EXE_vixel");

    // 1. `vixel img info --blurhash --thumbhash`
    let info_out = Command::new(vixel_bin)
        .args(["img", "info", "--blurhash", "--thumbhash"])
        .arg(&input_path)
        .output()
        .unwrap();
    assert!(
        info_out.status.success(),
        "info stderr: {}",
        String::from_utf8_lossy(&info_out.stderr)
    );
    let info_json: serde_json::Value = serde_json::from_slice(&info_out.stdout).unwrap();
    assert_eq!(info_json["width"], 120);
    assert_eq!(info_json["height"], 80);
    assert_eq!(info_json["type"], "png");
    assert!(!info_json["blurhash"].as_str().unwrap().is_empty());
    assert!(!info_json["thumbhash"].as_str().unwrap().is_empty());

    // 2. `vixel img process` with trim + pad + bg + png-quantize
    let out_png = dir.path().join("out_quant.png");
    let proc_png = Command::new(vixel_bin)
        .args(["img", "process"])
        .arg(&input_path)
        .args([
            "-o",
            out_png.to_str().unwrap(),
            "--trim",
            "10",
            "--width",
            "40",
            "--height",
            "40",
            "--fit",
            "pad",
            "--bg",
            "112233",
            "--png-quantize",
        ])
        .output()
        .unwrap();
    assert!(
        proc_png.status.success(),
        "process png stderr: {}",
        String::from_utf8_lossy(&proc_png.stderr)
    );
    let png_bytes = std::fs::read(&out_png).unwrap();
    assert!(png_bytes.windows(4).any(|w| w == b"PLTE"));
    let parsed_png = image::load_from_memory(&png_bytes).unwrap();
    assert_eq!((parsed_png.width(), parsed_png.height()), (40, 40));

    // 3. `vixel img process` with filters + max-bytes JPEG
    let out_jpg = dir.path().join("out_filtered.jpg");
    let proc_jpg = Command::new(vixel_bin)
        .args(["img", "process"])
        .arg(&input_path)
        .args([
            "-o",
            out_jpg.to_str().unwrap(),
            "--width",
            "80",
            "--height",
            "60",
            "--fit",
            "cover",
            "--rotate",
            "90",
            "--blur",
            "1.0",
            "--sharpen",
            "1.1",
            "--grayscale",
            "--watermark",
            "VIXEL",
            "--max-bytes",
            "10000",
            "--keep-metadata",
        ])
        .output()
        .unwrap();
    assert!(
        proc_jpg.status.success(),
        "process jpg stderr: {}",
        String::from_utf8_lossy(&proc_jpg.stderr)
    );
    let jpg_bytes = std::fs::read(&out_jpg).unwrap();
    assert!(jpg_bytes.len() <= 10000);

    // 4. `vixel img process -f thumbhash`
    let out_th = dir.path().join("out.th");
    let proc_th = Command::new(vixel_bin)
        .args(["img", "process"])
        .arg(&input_path)
        .args(["-o", out_th.to_str().unwrap(), "-f", "thumbhash"])
        .output()
        .unwrap();
    assert!(proc_th.status.success());
    assert!(!std::fs::read_to_string(&out_th).unwrap().is_empty());

    // 4b. `vixel process` hidden alias + --watermark-image + --blurhash-components + --auto-quality
    let out_bh = dir.path().join("out.bh");
    let proc_bh = Command::new(vixel_bin)
        .arg("process")
        .arg(&input_path)
        .args([
            "-o",
            out_bh.to_str().unwrap(),
            "-f",
            "blurhash",
            "--blurhash-components",
            "5x4",
        ])
        .output()
        .unwrap();
    assert!(proc_bh.status.success());

    let out_wm = dir.path().join("out_wm.webp");
    let proc_wm = Command::new(vixel_bin)
        .args(["img", "process"])
        .arg(&input_path)
        .arg("-o")
        .arg(&out_wm)
        .arg("--watermark-image")
        .arg(&input_path)
        .args([
            "--auto-quality",
            "0.90",
            "--fit",
            "contain",
            "--gravity",
            "southeast",
        ])
        .output()
        .unwrap();
    assert!(proc_wm.status.success());

    // 5. Missing input file fails cleanly
    let bad = Command::new(vixel_bin)
        .args(["img", "info"])
        .arg(dir.path().join("missing.png"))
        .output()
        .unwrap();
    assert!(!bad.status.success());
}

#[test]
fn test_vixel_server_cli_doctor_and_sign() {
    let server_bin = env!("CARGO_BIN_EXE_vixel-server");

    let doctor = Command::new(server_bin).arg("doctor").output().unwrap();
    assert!(doctor.status.success());
    let doctor_out = String::from_utf8_lossy(&doctor.stdout);
    assert!(
        doctor_out.to_ascii_lowercase().contains("worker") || doctor_out.contains("vixel"),
        "unexpected doctor output: {doctor_out}"
    );

    let sign = Command::new(server_bin)
        .args([
            "sign",
            "--key",
            "test-secret",
            "300x200,smart/https://example.com/photo.jpg",
        ])
        .output()
        .unwrap();
    assert!(sign.status.success());
    let signed_path = String::from_utf8_lossy(&sign.stdout);
    assert!(signed_path.trim().starts_with("/px/"));

    // Start `vixel-server serve` on ephemeral port 0 and shut it down cleanly with SIGTERM
    #[cfg(unix)]
    {
        let mut child = Command::new(server_bin)
            .args([
                "serve",
                "--host",
                "127.0.0.1",
                "--port",
                "0",
                "--workers",
                "1",
            ])
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let pid = child.id().to_string();
        let _ = Command::new("kill").args(["-TERM", &pid]).status();
        let status = child.wait().unwrap();
        assert!(status.success(), "server did not exit cleanly on SIGTERM");
    }

    // `vixel-server bench` against an ephemeral local TCP listener
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_flag = stop.clone();
    listener.set_nonblocking(true).unwrap();
    let srv = std::thread::spawn(move || {
        use std::io::{Read, Write};
        while !stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
            if let Ok((mut s, _)) = listener.accept() {
                let mut b = [0u8; 512];
                let _ = s.read(&mut b);
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
            } else {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    });
    let bench = Command::new(server_bin)
        .args([
            "bench",
            "--url",
            &format!("http://{addr}/ok"),
            "--concurrency",
            "1",
            "--duration",
            "1",
            "--json",
        ])
        .output()
        .unwrap();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = srv.join();
    assert!(
        bench.status.success(),
        "bench failed: {}",
        String::from_utf8_lossy(&bench.stderr)
    );

    // `vixel-server config validate`
    let validate = Command::new(server_bin)
        .args(["config", "validate"])
        .output()
        .unwrap();
    assert!(validate.status.success());
    assert!(String::from_utf8_lossy(&validate.stdout).contains("config ok"));
}
