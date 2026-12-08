use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::error::AppError;
use flate2::read::GzDecoder;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::roxmltree::{Document, ParsingOptions};
use resvg::usvg::{ImageHrefResolver, Options, Tree, fontdb};
use std::borrow::Cow;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// Maximum raw or decompressed SVG/SVGZ XML payload accepted (8 MiB).
const MAX_SVG_SOURCE_BYTES: usize = 8 * 1024 * 1024;
/// Maximum XML DOM nodes permitted in an SVG document.
const MAX_SVG_XML_NODES: u32 = 32_768;
/// Maximum XML nesting depth permitted in an SVG document.
const MAX_SVG_DEPTH: u32 = 256;
/// Maximum font files loaded from an opt-in `svg_fonts_dir`.
const MAX_FONT_FILES: usize = 256;

fn empty_fontdb() -> &'static Arc<fontdb::Database> {
    static EMPTY: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    EMPTY.get_or_init(|| Arc::new(fontdb::Database::new()))
}

/// Loads `.ttf`, `.otf`, and `.ttc` font files from an opt-in directory into a reusable `fontdb::Database`.
/// When `None` is passed, returns an empty database so zero system fonts are scanned and container size stays ~15 MB.
pub fn load_font_database(fonts_dir: Option<&Path>) -> Arc<fontdb::Database> {
    let Some(dir) = fonts_dir else {
        return empty_fontdb().clone();
    };
    let mut db = fontdb::Database::new();
    let mut loaded = 0usize;
    load_fonts_from_dir(dir, &mut db, &mut loaded, 0);
    Arc::new(db)
}

fn load_fonts_from_dir(dir: &Path, db: &mut fontdb::Database, loaded: &mut usize, depth: u8) {
    if depth > 4 || *loaded >= MAX_FONT_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if *loaded >= MAX_FONT_FILES {
            break;
        }
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            load_fonts_from_dir(&path, db, loaded, depth + 1);
        } else if ft.is_file()
            && let Some(ext) = path.extension().and_then(|e| e.to_str())
            && matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc")
            && let Ok(bytes) = std::fs::read(&path)
        {
            db.load_font_data(bytes);
            *loaded += 1;
        }
    }
}

fn looks_like_svg_prefix(raw: &[u8]) -> bool {
    let prefix = &raw[..raw.len().min(4096)];
    let without_bom = prefix.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(prefix);
    let trimmed = without_bom.trim_ascii_start();
    starts_with_ascii_case_insensitive(trimmed, b"<svg")
        || (starts_with_ascii_case_insensitive(trimmed, b"<?xml")
            && contains_ascii_case_insensitive(trimmed, b"<svg"))
        || (starts_with_ascii_case_insensitive(trimmed, b"<!doctype svg")
            && contains_ascii_case_insensitive(trimmed, b"<svg"))
}

fn starts_with_ascii_case_insensitive(haystack: &[u8], prefix: &[u8]) -> bool {
    haystack
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// Fast heuristic check for XML/SVG or gzipped `.svgz` payloads.
pub fn looks_like_svg(bytes: &[u8]) -> bool {
    if bytes.len() < 5 {
        return false;
    }
    // Gzipped SVGZ magic (`1F 8B`): peek first 4 KiB of decompressed stream to confirm it's an SVG
    // so non-SVG `.gz` archives fall through as `UnsupportedFormat` without misreporting.
    if bytes[0] == 0x1F && bytes[1] == 0x8B {
        let mut head = Vec::with_capacity(4096);
        if GzDecoder::new(bytes)
            .take(4096)
            .read_to_end(&mut head)
            .is_err()
        {
            return false;
        }
        return looks_like_svg_prefix(&head);
    }
    looks_like_svg_prefix(bytes)
}

fn decode_svg_xml_str(bytes: &[u8]) -> Result<Cow<'_, str>, AppError> {
    if bytes.len() > MAX_SVG_SOURCE_BYTES {
        return Err(AppError::PayloadTooLarge(
            "SVG input exceeds 8 MiB limit".into(),
        ));
    }

    let xml: Cow<'_, str> = if bytes.starts_with(&[0x1F, 0x8B]) {
        let mut out = Vec::new();
        let read_cap = (MAX_SVG_SOURCE_BYTES + 1) as u64;
        GzDecoder::new(bytes)
            .take(read_cap)
            .read_to_end(&mut out)
            .map_err(|e| AppError::BadRequest(format!("malformed SVGZ gzip stream: {e}")))?;
        if out.len() > MAX_SVG_SOURCE_BYTES {
            return Err(AppError::PayloadTooLarge(
                "decompressed SVGZ exceeds 8 MiB limit".into(),
            ));
        }
        let text = String::from_utf8(out)
            .map_err(|_| AppError::BadRequest("SVGZ payload is not valid UTF-8".into()))?;
        Cow::Owned(text)
    } else {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| AppError::BadRequest("SVG payload is not valid UTF-8".into()))?;
        Cow::Borrowed(text)
    };

    // Reject XML entity declarations anywhere in the document (prevents "billion laughs" expansion
    // while still permitting benign W3C `<!DOCTYPE svg PUBLIC ...>` headers).
    if contains_ascii_case_insensitive(xml.as_bytes(), b"<!entity") {
        return Err(AppError::BadRequest(
            "SVG DOCTYPE ENTITY declarations are forbidden".into(),
        ));
    }

    Ok(xml)
}

fn contains_ascii_case_insensitive(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() || haystack.len() < needle_lower.len() {
        return false;
    }
    haystack
        .windows(needle_lower.len())
        .any(|w| w.eq_ignore_ascii_case(needle_lower))
}

fn sandboxed_usvg_options(fontdb: Option<&Arc<fontdb::Database>>) -> Options<'static> {
    Options {
        resources_dir: None,
        max_depth: MAX_SVG_DEPTH,
        fontdb: fontdb.cloned().unwrap_or_else(|| empty_fontdb().clone()),
        image_href_resolver: ImageHrefResolver {
            // Strictly forbid external file reads, network URLs, and nested data URIs.
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    }
}

fn parse_svg_tree(bytes: &[u8], fontdb: Option<&Arc<fontdb::Database>>) -> Result<Tree, AppError> {
    let xml = decode_svg_xml_str(bytes)?;
    let xml_opts = ParsingOptions {
        allow_dtd: true,
        nodes_limit: MAX_SVG_XML_NODES,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(&xml, xml_opts)
        .map_err(|e| AppError::BadRequest(format!("invalid or oversized SVG XML: {e}")))?;
    let opts = sandboxed_usvg_options(fontdb);
    Tree::from_xmltree(&doc, &opts)
        .map_err(|e| AppError::Processing(format!("invalid or unsafe SVG: {e}")))
}

/// Inspects SVG/SVGZ intrinsic dimensions without rasterizing pixels.
pub fn sniff_svg_dimensions(bytes: &[u8]) -> Result<(u32, u32), AppError> {
    let tree = parse_svg_tree(bytes, None)?;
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
    fontdb: Option<&Arc<fontdb::Database>>,
) -> Result<PixelBuffer, AppError> {
    let tree = parse_svg_tree(bytes, fontdb)?;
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
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write;

    fn gzip_bytes(raw: &[u8]) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::best());
        enc.write_all(raw).unwrap();
        enc.finish().unwrap()
    }

    #[test]
    fn svg_rasterizes_at_arbitrary_target_dimensions_and_rejects_entity_bombs() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
            <rect width="100" height="50" fill="rgb(20, 120, 220)"/>
        </svg>"#;
        assert!(looks_like_svg(svg));
        assert_eq!(sniff_svg_dimensions(svg).unwrap(), (100, 50));

        // Direct vector rasterization to 400x200
        let buf = rasterize_svg(svg, Some((400, 200)), 16 * 1024 * 1024, None).unwrap();
        assert_eq!((buf.width, buf.height), (400, 200));
        assert_eq!(buf.layout, ChannelLayout::Rgba8);
        assert_eq!(&buf.data[..4], &[20, 120, 220, 255]);

        // XML entity-expansion ("billion laughs") payload is rejected
        let entity_bomb = br#"<?xml version="1.0"?>
        <!DOCTYPE lolz [ <!ENTITY lol "lol"> ]>
        <svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
            <text>&lol;</text>
        </svg>"#;
        assert!(parse_svg_tree(entity_bomb, None).is_err());

        // Gzipped entity bomb inside `.svgz` is also rejected
        let svgz_entity = gzip_bytes(entity_bomb);
        assert!(parse_svg_tree(&svgz_entity, None).is_err());
    }

    #[test]
    fn svgz_valid_renders_and_gzip_decompression_bomb_is_rejected() {
        let svg = br#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20">
            <rect width="40" height="20" fill="rgb(240, 60, 40)"/>
        </svg>"#;
        let svgz = gzip_bytes(svg);
        assert!(looks_like_svg(&svgz));
        let buf = rasterize_svg(&svgz, Some((80, 40)), 4 * 1024 * 1024, None).unwrap();
        assert_eq!((buf.width, buf.height), (80, 40));
        assert_eq!(&buf.data[..4], &[240, 60, 40, 255]);

        // Small compressed `.svgz` (~9 KiB) expanding past MAX_SVG_SOURCE_BYTES (8 MiB) must be rejected
        let mut bomb_raw = Vec::with_capacity(MAX_SVG_SOURCE_BYTES + 4096);
        bomb_raw.extend_from_slice(
            b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><!--",
        );
        bomb_raw.resize(MAX_SVG_SOURCE_BYTES + 2048, b'A');
        bomb_raw.extend_from_slice(b"--></svg>");
        let bomb_svgz = gzip_bytes(&bomb_raw);
        assert!(bomb_svgz.len() < 64 * 1024);
        let err = parse_svg_tree(&bomb_svgz, None).unwrap_err();
        assert!(matches!(err, AppError::PayloadTooLarge(_)));
    }

    #[test]
    fn svg_excessive_xml_node_count_is_rejected() {
        let mut xml =
            String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">"#);
        for _ in 0..(MAX_SVG_XML_NODES + 10) {
            xml.push_str("<g/>");
        }
        xml.push_str("</svg>");
        assert!(parse_svg_tree(xml.as_bytes(), None).is_err());
    }

    #[test]
    fn svg_rejects_invalid_gzip_non_svg_and_tight_pixel_budget() {
        assert!(parse_svg_tree(&[0x1F, 0x8B, 0x08, 0x00, 0xFF], None).is_err());
        assert!(parse_svg_tree(b"<html><body>not svg</body></html>", None).is_err());
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><rect width="100" height="100" fill="red"/></svg>"#;
        assert!(matches!(
            rasterize_svg(svg, Some((100, 100)), 100, None),
            Err(AppError::ImageBomb(_) | AppError::Overloaded(_))
        ));

        // load_font_database with nested dir & dummy .ttf + short/UTF-8/depth errors
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("bad.ttf"), b"not-a-ttf").unwrap();
        let _db = load_font_database(Some(dir.path()));

        assert!(!looks_like_svg(b"<sv"));
        assert!(parse_svg_tree(&[0xFF, 0xFE, 0xFD, 0xFC, 0xFB], None).is_err());

        let mut deep =
            String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">"#);
        for _ in 0..270 {
            deep.push_str("<g>");
        }
        for _ in 0..270 {
            deep.push_str("</g>");
        }
        deep.push_str("</svg>");
        assert!(parse_svg_tree(deep.as_bytes(), None).is_err());

        let buf_nat = rasterize_svg(svg, None, 1024 * 1024, None).unwrap();
        assert_eq!((buf_nat.width, buf_nat.height), (100, 100));
    }
}
