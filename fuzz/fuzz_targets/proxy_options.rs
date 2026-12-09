#![no_main]

use libfuzzer_sys::fuzz_target;
use std::collections::HashMap;
use vixel::config::{AppConfig, WatermarkPreset};
use vixel::server::auth::SecurityGuard;
use vixel::server::routes_proxy::parse_proxy_options_with_presets;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };

    let mut presets = HashMap::new();
    presets.insert("avatar".to_string(), "128x128,smart,webp,q80".to_string());

    let mut watermarks = HashMap::new();
    watermarks.insert(
        "wm".to_string(),
        WatermarkPreset {
            text: Some("vixel".to_string()),
            opacity: 0.6,
            position: "southeast".to_string(),
            scale: 0.05,
            x_offset: 8,
            y_offset: 8,
            ..Default::default()
        },
    );

    let _ = parse_proxy_options_with_presets(input, &presets, false, &watermarks);
    let _ = parse_proxy_options_with_presets(input, &presets, true, &watermarks);

    let mut cfg = AppConfig::default();
    cfg.hmac_keys = vec!["fuzz-secret-key".to_string()];
    cfg.allow_unsigned = false;
    let guard = SecurityGuard::new(&cfg);
    let sig = SecurityGuard::sign_path("fuzz-secret-key", input);
    assert!(guard.verify_proxy_signature(&sig, input).is_ok());
    let _ = guard.verify_proxy_signature(input, input);
});
