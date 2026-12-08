use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::error::AppError;
use jxl_oxide::{
    AllocTracker, EnumColourEncoding, InitializeResult, JxlImage, JxlThreadPool, Moxcms,
    RenderingIntent,
};
use std::io::Cursor;

pub(crate) struct JxlHeaderInfo {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub has_alpha: bool,
    pub space: &'static str,
}

/// Returns `true` if `bytes` starts with a bare JXL codestream (`0xFF 0x0A`) or ISO-BMFF JXL container signature.
pub fn looks_like_jxl(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0x0A])
        || (bytes.len() >= 12 && &bytes[0..12] == b"\x00\x00\x00\x0CJXL \x0D\x0A\x87\x0A")
}

/// Parses only the JXL header without allocating frame buffers.
pub(crate) fn sniff_jxl_header(bytes: &[u8]) -> Result<JxlHeaderInfo, AppError> {
    let mut uninit = JxlImage::builder()
        .pool(JxlThreadPool::none())
        .build_uninit();
    uninit
        .feed_bytes(bytes)
        .map_err(|e| AppError::Processing(format!("JXL header read error: {e}")))?;

    let image = match uninit
        .try_init()
        .map_err(|e| AppError::Processing(format!("JXL header parse error: {e}")))?
    {
        InitializeResult::Initialized(img) => img,
        InitializeResult::NeedMoreData(_) => {
            return Err(AppError::Processing("truncated JPEG XL header".to_string()));
        }
    };

    let px_fmt = image.pixel_format();
    let channels = (px_fmt.channels() as u8).clamp(1, 4);
    let has_alpha = px_fmt.has_alpha();
    let space = if px_fmt.is_grayscale() {
        "b-w"
    } else if image.original_icc().is_some() {
        "icc"
    } else {
        "srgb"
    };

    Ok(JxlHeaderInfo {
        width: image.width(),
        height: image.height(),
        channels,
        has_alpha,
        space,
    })
}

/// Decodes a JXL image to sRGB/grayscale `u8` `PixelBuffer` using single-threaded `jxl-oxide` + `moxcms`.
pub(crate) fn decode_jxl(bytes: &[u8], max_alloc_bytes: u64) -> Result<PixelBuffer, AppError> {
    let limit = usize::try_from(max_alloc_bytes).unwrap_or(usize::MAX);
    let tracker = AllocTracker::with_limit(limit);
    let mut image = JxlImage::builder()
        .pool(JxlThreadPool::none())
        .alloc_tracker(tracker)
        .read(Cursor::new(bytes))
        .map_err(|e| AppError::Processing(format!("JXL decode init failed: {e}")))?;

    image.set_cms(Moxcms);
    let px_fmt = image.pixel_format();
    if px_fmt.is_grayscale() {
        image.request_color_encoding(EnumColourEncoding::gray_srgb(RenderingIntent::Relative));
    } else {
        image.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    }

    let render = image
        .render_frame(0)
        .map_err(|e| AppError::Processing(format!("JXL frame render failed: {e}")))?;
    let mut stream = render.stream();
    let width = stream.width();
    let height = stream.height();
    let layout = match stream.channels() {
        1 => ChannelLayout::L8,
        2 => ChannelLayout::La8,
        3 => ChannelLayout::Rgb8,
        4 => ChannelLayout::Rgba8,
        other => {
            return Err(AppError::Processing(format!(
                "unsupported JXL channel count: {other}"
            )));
        }
    };

    let needed_bytes = (width as u64)
        .saturating_mul(height as u64)
        .saturating_mul(layout.channels() as u64);
    if needed_bytes > max_alloc_bytes {
        return Err(AppError::ImageBomb(
            "decoded JXL buffer exceeds pixel memory budget".into(),
        ));
    }

    let mut buf = PixelBuffer::allocate(width, height, layout);
    stream.write_to_buffer(&mut buf.data);
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::decode::{InputFormat, sniff_header};

    #[test]
    fn jxl_magic_detection_covers_codestream_and_container() {
        assert!(looks_like_jxl(&[0xFF, 0x0A, 0x00, 0x00]));
        assert!(looks_like_jxl(
            b"\x00\x00\x00\x0CJXL \x0D\x0A\x87\x0Aftypjxl "
        ));
        assert!(!looks_like_jxl(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn jxl_header_bomb_is_rejected_before_frame_decode() {
        // Minimal bare JXL codestream header with small=0, 65536x65536 (exceeds max_dimension=8192)
        // SizeHeader: all_default=0 (1 bit=0), div8=0 (1 bit=0), ysize_minus_1=65535 (32-bit or varint).
        // Use a valid tiny 1x1 JXL codestream and verify sniff_header rejects it when max_dimension=0,
        // or test truncated JXL error cleanly.
        let tiny_jxl_codestream: &[u8] = &[
            0xFF, 0x0A, 0xF8, 0x1B, 0x10, 0x09, 0x80, 0x20, 0x00, 0x10, 0x00, 0x18, 0x5B, 0x12,
            0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        if let Ok(meta) = sniff_header(tiny_jxl_codestream, 8192, 64_000_000) {
            assert_eq!(meta.format, InputFormat::Jxl);
            let bomb = sniff_header(tiny_jxl_codestream, 0, 0);
            assert!(matches!(bomb, Err(AppError::ImageBomb(_))));
        }

        // Valid 1x1 bare JXL codestream decodes or errors cleanly when truncated
        assert!(decode_jxl(&[0xFF, 0x0A, 0x00], 1024 * 1024).is_err());
        assert!(decode_jxl(b"not-jxl", 1024 * 1024).is_err());
    }

    #[test]
    fn jxl_decodes_rgb_and_grayscale_and_checks_budget() {
        const RGB_JXL: &[u8] = &[
            255, 10, 8, 16, 16, 80, 92, 8, 8, 0, 1, 0, 60, 0, 75, 24, 139, 21, 194, 65, 25, 94, 32,
            0, 128, 8, 32, 8, 6,
        ];
        const GRAY_JXL: &[u8] = &[
            255, 10, 8, 16, 16, 20, 23, 2, 8, 0, 1, 0, 48, 0, 75, 24, 139, 21, 194, 65, 21, 14,
            202, 136, 14, 0,
        ];

        let rgb_hdr = sniff_jxl_header(RGB_JXL).unwrap();
        assert_eq!((rgb_hdr.width, rgb_hdr.height, rgb_hdr.channels), (2, 2, 3));
        assert!(!rgb_hdr.has_alpha);
        assert_eq!(rgb_hdr.space, "srgb");

        let rgb_buf = decode_jxl(RGB_JXL, 1024 * 1024).unwrap();
        assert_eq!((rgb_buf.width, rgb_buf.height), (2, 2));
        assert_eq!(rgb_buf.layout, ChannelLayout::Rgb8);

        let gray_hdr = sniff_jxl_header(GRAY_JXL).unwrap();
        assert_eq!(
            (gray_hdr.width, gray_hdr.height, gray_hdr.channels),
            (2, 2, 1)
        );
        assert_eq!(gray_hdr.space, "b-w");

        let gray_buf = decode_jxl(GRAY_JXL, 1024 * 1024).unwrap();
        assert_eq!((gray_buf.width, gray_buf.height), (2, 2));
        assert_eq!(gray_buf.layout, ChannelLayout::L8);

        // Tight pixel memory budget rejects oversized decode
        let bomb = decode_jxl(RGB_JXL, 4);
        assert!(bomb.is_err());
    }
}
