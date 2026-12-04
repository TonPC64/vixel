use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::error::AppError;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{ImageHrefResolver, Options, Tree};

/// Maximum raw SVG/SVGZ payload accepted to bound XML parsing work (8 MiB).
const MAX_SVG_SOURCE_BYTES: usize = 8 * 1024 * 1024;

/// Fast heuristic check for XML/SVG or gzipped `.svgz` payloads.
pub fn looks_like_svg(bytes: &[u8]) -> bool {
    if bytes.len() < 5 {
        return false;
    }
    // Gzipped SVGZ magic (`1F 8B`)
    if bytes[0] == 0x1F && bytes[1] == 0x8B {
        return true;
    }
    let prefix = &bytes[..bytes.len().min(4096)];
    let Ok(text) = std::str::from_utf8(prefix) else {
        return false;
    };
    let trimmed = text.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("<svg")
        || (lower.starts_with("<?xml") && lower.contains("<svg"))
        || (lower.starts_with("<!doctype svg") && lower.contains("<svg"))
}

fn sandboxed_usvg_options() -> Options<'static> {
    Options {
        resources_dir: None,
        image_href_resolver: ImageHrefResolver {
            // Strictly forbid external file reads, network URLs, and nested data URIs.
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    }
}

fn parse_svg_tree(bytes: &[u8]) -> Result<Tree, AppError> {
    if bytes.len() > MAX_SVG_SOURCE_BYTES {
        return Err(AppError::PayloadTooLarge(
            "SVG input exceeds 8 MiB limit".into(),
        ));
    }
    if let Ok(head) = std::str::from_utf8(&bytes[..bytes.len().min(65_536)])
        && head.to_ascii_lowercase().contains("<!entity")
    {
        return Err(AppError::BadRequest(
            "SVG DOCTYPE ENTITY declarations are forbidden".into(),
        ));
    }
    let opts = sandboxed_usvg_options();
    Tree::from_data(bytes, &opts)
        .map_err(|e| AppError::Processing(format!("invalid or unsafe SVG: {e}")))
}

/// Inspects SVG/SVGZ intrinsic dimensions without rasterizing pixels.
pub fn sniff_svg_dimensions(bytes: &[u8]) -> Result<(u32, u32), AppError> {
    let tree = parse_svg_tree(bytes)?;
    let size = tree.size();
    let w = (size.width().round() as u32).max(1);
    let h = (size.height().round() as u32).max(1);
    Ok((w, h))
}

/// Rasterizes an SVG/SVGZ directly at `(target_w, target_h)` in a sandboxed `tiny-skia` pixmap,
/// returning straight-alpha `ChannelLayout::Rgba8` pixels.
pub fn rasterize_svg(
    bytes: &[u8],
    target_size: Option<(u32, u32)>,
    max_alloc_bytes: u64,
) -> Result<PixelBuffer, AppError> {
    let tree = parse_svg_tree(bytes)?;
    let intrinsic = tree.size();
    let iw = intrinsic.width().max(1.0);
    let ih = intrinsic.height().max(1.0);

    let (dst_w, dst_h) = match target_size {
        Some((w, h)) => (w.max(1), h.max(1)),
        None => ((iw.round() as u32).max(1), (ih.round() as u32).max(1)),
    };

    let needed_bytes = u64::from(dst_w)
        .saturating_mul(u64::from(dst_h))
        .saturating_mul(4);
    if needed_bytes > max_alloc_bytes {
        return Err(AppError::ImageBomb(
            "SVG rasterization target exceeds pixel memory budget".into(),
        ));
    }

    let mut pixmap = Pixmap::new(dst_w, dst_h).ok_or_else(|| {
        AppError::Processing(format!("failed to allocate {dst_w}x{dst_h} SVG pixmap"))
    })?;

    let sx = dst_w as f32 / iw;
    let sy = dst_h as f32 / ih;
    let transform = Transform::from_scale(sx, sy);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // `tiny_skia::Pixmap` stores premultiplied RGBA; convert to Vixel's straight RGBA8 layout.
    let mut rgba = pixmap.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            let a16 = u16::from(a);
            px[0] = ((u16::from(px[0]) * 255 + a16 / 2) / a16).min(255) as u8;
            px[1] = ((u16::from(px[1]) * 255 + a16 / 2) / a16).min(255) as u8;
            px[2] = ((u16::from(px[2]) * 255 + a16 / 2) / a16).min(255) as u8;
        }
    }

    Ok(PixelBuffer::new(dst_w, dst_h, ChannelLayout::Rgba8, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_rasterizes_at_arbitrary_target_dimensions_and_rejects_entity_bombs() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
            <rect width="100" height="50" fill="rgb(20, 120, 220)"/>
        </svg>"#;
        assert!(looks_like_svg(svg));
        assert_eq!(sniff_svg_dimensions(svg).unwrap(), (100, 50));

        // Direct vector rasterization to 400x200
        let buf = rasterize_svg(svg, Some((400, 200)), 16 * 1024 * 1024).unwrap();
        assert_eq!((buf.width, buf.height), (400, 200));
        assert_eq!(buf.layout, ChannelLayout::Rgba8);
        assert_eq!(&buf.data[..4], &[20, 120, 220, 255]);

        // XML entity-expansion ("billion laughs") payload is rejected
        let entity_bomb = br#"<?xml version="1.0"?>
        <!DOCTYPE lolz [ <!ENTITY lol "lol"> ]>
        <svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
            <text>&lol;</text>
        </svg>"#;
        assert!(parse_svg_tree(entity_bomb).is_err());
    }
}
