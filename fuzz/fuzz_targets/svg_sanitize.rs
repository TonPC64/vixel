#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = vixel::engine::svg::rasterize_svg(data, Some((256, 256)), 8 * 1024 * 1024, None);
});
