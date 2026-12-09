#![no_main]

use libfuzzer_sys::fuzz_target;
use vixel::engine::color::{
    classify_icc_slice, inspect_color_and_metadata, inspect_heif_color_and_metadata,
};
use vixel::engine::ops::ResolvedFormat;

fuzz_target!(|data: &[u8]| {
    let _ = classify_icc_slice(data);
    for fmt in [
        ResolvedFormat::Jpeg,
        ResolvedFormat::Png,
        ResolvedFormat::Webp,
        ResolvedFormat::Tiff,
        ResolvedFormat::Avif,
    ] {
        let _ = inspect_color_and_metadata(data, fmt, true);
    }
    let _ = inspect_heif_color_and_metadata(data, true);
});
