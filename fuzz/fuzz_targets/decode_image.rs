#![no_main]

use libfuzzer_sys::fuzz_target;
use vixel::engine::decode::{decode_pixels, sniff_header};

fuzz_target!(|data: &[u8]| {
    if let Ok(meta) = sniff_header(data, 2048, 4_000_000) {
        let _ = decode_pixels(data, &meta, Some((1, 8)), 16 * 1024 * 1024);
    }
});
