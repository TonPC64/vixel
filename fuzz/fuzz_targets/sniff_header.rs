#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = vixel::engine::decode::sniff_header(data, 16_384, 100_000_000);
    let _ = vixel::engine::svg::sniff_svg_dimensions(data);
});
