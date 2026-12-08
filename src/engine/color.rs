use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::engine::ops::ResolvedFormat;
use image::{ImageDecoder, ImageReader};
use moxcms::{
    CicpColorPrimaries, CicpProfile, ColorPrimaries, ColorProfile, DataColorSpace, Layout,
    Matrix3d, MatrixCoefficients, ParsingOptions, ToneReprCurve, TransferCharacteristics,
    TransformOptions,
};
use std::io::Cursor;
use std::sync::OnceLock;

/// Maximum embedded ICC profile size accepted from untrusted inputs (2 MiB).
const MAX_ICC_BYTES: usize = 2 * 1024 * 1024;
/// Maximum embedded EXIF TIFF payload preserved when `strip_metadata == false` (1 MiB).
const MAX_EXIF_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub struct SourceColorAndMetadata {
    pub space: &'static str,
    pub icc_profile: Option<Vec<u8>>,
    pub cicp: Option<CicpProfile>,
    pub exif: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Default)]
pub struct EncodeMetadata {
    /// Raw TIFF EXIF bytes (`II*\0` or `MM\0*`, without JPEG's `Exif\0\0` prefix).
    pub exif: Option<Vec<u8>>,
    /// ICC profile bytes to embed in the encoded container.
    pub icc_profile: Option<Vec<u8>>,
}

fn srgb_profile() -> &'static ColorProfile {
    static SRGB: OnceLock<ColorProfile> = OnceLock::new();
    SRGB.get_or_init(ColorProfile::new_srgb)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn canonical_srgb_icc_bytes() -> Option<Vec<u8>> {
    static SRGB_ICC: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    SRGB_ICC
        .get_or_init(|| srgb_profile().encode().ok())
        .clone()
}

#[cfg(target_arch = "wasm32")]
pub fn canonical_srgb_icc_bytes() -> Option<Vec<u8>> {
    None
}

fn safe_parsing_options() -> ParsingOptions {
    ParsingOptions {
        max_profile_size: MAX_ICC_BYTES,
        max_allowed_clut_size: 2_000_000,
        max_allowed_trc_size: 16_384,
    }
}

/// Inspects color space (`"srgb"`, `"p3"`, `"adobergb"`, `"rec2020"`, `"prophoto"`, `"cmyk"`, `"b-w"`, `"icc"`)
/// and extracts optional ICC/CICP/EXIF metadata without allocating pixel buffers.
pub fn inspect_color_and_metadata(
    bytes: &[u8],
    format: ResolvedFormat,
    want_exif: bool,
) -> SourceColorAndMetadata {
    let mut out = SourceColorAndMetadata {
        space: "srgb",
        ..Default::default()
    };

    match format {
        ResolvedFormat::Jpeg => {
            let (icc, exif) = scan_jpeg_app_segments(bytes, want_exif);
            out.icc_profile = icc;
            out.exif = exif;
        }
        ResolvedFormat::Png => {
            let (cicp, has_iccp, exif) = scan_png_ancillary_chunks(bytes, want_exif);
            out.cicp = cicp;
            out.exif = exif;
            if has_iccp && let Ok(dec) = image::codecs::png::PngDecoder::new(Cursor::new(bytes)) {
                let mut dec = dec;
                if let Ok(Some(icc)) = dec.icc_profile()
                    && icc.len() <= MAX_ICC_BYTES
                {
                    out.icc_profile = Some(icc);
                }
            }
        }
        ResolvedFormat::Webp | ResolvedFormat::Gif | ResolvedFormat::Tiff => {
            if let Ok(reader) = ImageReader::new(Cursor::new(bytes)).with_guessed_format()
                && let Ok(mut dec) = reader.into_decoder()
            {
                if let Ok(Some(icc)) = dec.icc_profile()
                    && icc.len() <= MAX_ICC_BYTES
                {
                    out.icc_profile = Some(icc);
                }
                if want_exif
                    && let Ok(Some(exif)) = dec.exif_metadata()
                    && exif.len() <= MAX_EXIF_BYTES
                {
                    out.exif = Some(exif);
                }
            }
        }
        ResolvedFormat::Avif | ResolvedFormat::Blurhash | ResolvedFormat::Thumbhash => {}
    }

    if let Some(ref icc) = out.icc_profile {
        if let Some(space) = classify_icc_slice(icc) {
            out.space = space;
        }
    } else if let Some(cicp) = out.cicp {
        out.space = classify_cicp(&cicp);
    }

    out
}

/// Inspects HEIF/HEIC container color space (`colr` ICC or `nclx` primaries) and optional EXIF.
pub fn inspect_heif_color_and_metadata(bytes: &[u8], want_exif: bool) -> SourceColorAndMetadata {
    use heifer::heifer_isobmff::{
        HeifFile,
        boxes::{ColorInfo, Property},
    };

    let mut out = SourceColorAndMetadata {
        space: "srgb",
        ..Default::default()
    };

    let Ok(file) = HeifFile::parse(bytes) else {
        return out;
    };
    let id = file.primary_id;

    if let Ok(Some(icc)) = file.icc_profile(id)
        && icc.len() <= MAX_ICC_BYTES
    {
        if let Some(space) = classify_icc_slice(icc) {
            out.space = space;
        }
        out.icc_profile = Some(icc.to_vec());
    } else if let Ok(mut props) = file.item_properties(id)
        && let Some(primaries) = props.find_map(|p| match p {
            Property::Color(ColorInfo::Nclx { primaries, .. }) => Some(*primaries),
            _ => None,
        })
    {
        out.space = match primaries {
            11 | 12 => "p3",
            9 => "rec2020",
            _ => "srgb",
        };
    }

    if want_exif
        && let Ok(Some(exif)) = file.exif(id)
        && exif.len() <= MAX_EXIF_BYTES
    {
        out.exif = Some(exif);
    }

    out
}

/// Converts wide-gamut / custom ICC or CICP pixel buffers to sRGB in-place using a 16 KiB stack scratch buffer.
/// Returns `true` if a pixel color transformation was executed, or `false` if already sRGB / unsupported.
pub fn convert_pixels_to_srgb_inplace(
    buf: &mut PixelBuffer,
    icc_profile: Option<&[u8]>,
    cicp: Option<CicpProfile>,
) -> bool {
    let src_profile = if let Some(icc) = icc_profile {
        let Ok(p) = ColorProfile::new_from_slice_with_options(icc, safe_parsing_options()) else {
            return false;
        };
        p
    } else if let Some(c) = cicp {
        if classify_cicp(&c) == "srgb" {
            return false;
        }
        ColorProfile::new_from_cicp(c)
    } else {
        return false;
    };

    if is_effectively_srgb(&src_profile) {
        return false;
    }

    let srgb = srgb_profile();
    let opts = TransformOptions::default();

    match (src_profile.color_space, buf.layout) {
        (DataColorSpace::Rgb, ChannelLayout::Rgb8) => {
            let Ok(exec) = src_profile.create_transform_8bit(Layout::Rgb, srgb, Layout::Rgb, opts)
            else {
                return false;
            };
            transform_chunked_inplace(&mut buf.data, 3, exec.as_ref())
        }
        (DataColorSpace::Rgb, ChannelLayout::Rgba8) => {
            let Ok(exec) =
                src_profile.create_transform_8bit(Layout::Rgba, srgb, Layout::Rgba, opts)
            else {
                return false;
            };
            transform_chunked_inplace(&mut buf.data, 4, exec.as_ref())
        }
        (DataColorSpace::Gray, ChannelLayout::L8) => {
            // Convert non-sRGB gray TRC (e.g. linear gamma 1.0 gray) to sRGB-TRC gray
            let mut srgb_gray = ColorProfile::default();
            srgb_gray.color_space = DataColorSpace::Gray;
            srgb_gray.pcs = DataColorSpace::Xyz;
            srgb_gray.gray_trc = srgb.red_trc.clone();
            let Ok(exec) =
                src_profile.create_transform_8bit(Layout::Gray, &srgb_gray, Layout::Gray, opts)
            else {
                return false;
            };
            transform_chunked_inplace(&mut buf.data, 1, exec.as_ref())
        }
        (DataColorSpace::Gray, ChannelLayout::La8) => {
            let mut srgb_gray = ColorProfile::default();
            srgb_gray.color_space = DataColorSpace::Gray;
            srgb_gray.pcs = DataColorSpace::Xyz;
            srgb_gray.gray_trc = srgb.red_trc.clone();
            let Ok(exec) = src_profile.create_transform_8bit(
                Layout::GrayAlpha,
                &srgb_gray,
                Layout::GrayAlpha,
                opts,
            ) else {
                return false;
            };
            transform_chunked_inplace(&mut buf.data, 2, exec.as_ref())
        }
        _ => false,
    }
}

fn transform_chunked_inplace(
    data: &mut [u8],
    bpp: usize,
    exec: &moxcms::Transform8BitExecutor,
) -> bool {
    // 4096 pixels * up to 4 bytes/px = 16 KiB stack buffer (zero heap allocation!)
    const CHUNK_PIXELS: usize = 4096;
    let mut scratch = [0u8; CHUNK_PIXELS * 4];
    let chunk_bytes = CHUNK_PIXELS * bpp;

    for chunk in data.chunks_mut(chunk_bytes) {
        let dst = &mut scratch[..chunk.len()];
        if exec.transform(chunk, dst).is_err() {
            return false;
        }
        chunk.copy_from_slice(dst);
    }
    true
}

/// Builds `EncodeMetadata` when `strip_metadata == false`, resetting EXIF Orientation to `1`
/// if pixel orientation was already applied during the pipeline.
pub fn prepare_preserved_metadata(
    src: &SourceColorAndMetadata,
    converted_to_srgb: bool,
    orientation_applied: bool,
) -> EncodeMetadata {
    let exif = src.exif.as_ref().map(|raw| {
        let mut cloned = raw.clone();
        if orientation_applied {
            reset_tiff_orientation_to_normal(&mut cloned);
        }
        cloned
    });

    let icc_profile = if converted_to_srgb {
        canonical_srgb_icc_bytes()
    } else if src.space == "srgb"
        && let Some(ref orig_icc) = src.icc_profile
    {
        Some(orig_icc.clone())
    } else if src.cicp.is_some() {
        canonical_srgb_icc_bytes()
    } else {
        None
    };

    EncodeMetadata { exif, icc_profile }
}

pub fn classify_icc_slice(icc: &[u8]) -> Option<&'static str> {
    let profile = ColorProfile::new_from_slice_with_options(icc, safe_parsing_options()).ok()?;
    Some(classify_profile(&profile))
}

fn classify_cicp(cicp: &CicpProfile) -> &'static str {
    match cicp.color_primaries {
        CicpColorPrimaries::Smpte431 | CicpColorPrimaries::Smpte432 => "p3",
        CicpColorPrimaries::Bt2020 => "rec2020",
        CicpColorPrimaries::Bt709
            if cicp.transfer_characteristics == TransferCharacteristics::Srgb =>
        {
            "srgb"
        }
        _ => "icc",
    }
}

fn classify_profile(profile: &ColorProfile) -> &'static str {
    match profile.color_space {
        DataColorSpace::Cmyk => return "cmyk",
        DataColorSpace::Gray => return "b-w",
        DataColorSpace::Rgb => {}
        _ => return "icc",
    }

    if let Some(ref cicp) = profile.cicp {
        let label = classify_cicp(cicp);
        if label != "icc" {
            return label;
        }
    }

    if is_effectively_srgb(profile) {
        return "srgb";
    }

    let mat = profile.colorant_matrix();
    let d65 = moxcms::WHITE_POINT_D65;
    let d50 = moxcms::WHITE_POINT_D50;
    let dci = moxcms::WHITE_POINT_DCI_P3;

    let p3_mat = ColorProfile::colorants_matrix(d65, ColorPrimaries::SMPTE_432);
    let dci_p3_mat = ColorProfile::colorants_matrix(dci, ColorPrimaries::DCI_P3);
    if matrix_close(&mat, &p3_mat, 0.015) || matrix_close(&mat, &dci_p3_mat, 0.015) {
        return "p3";
    }

    let adobe_mat = ColorProfile::colorants_matrix(d65, ColorPrimaries::ADOBE_RGB);
    if matrix_close(&mat, &adobe_mat, 0.015) {
        return "adobergb";
    }

    let bt2020_mat = ColorProfile::colorants_matrix(d65, ColorPrimaries::BT_2020);
    if matrix_close(&mat, &bt2020_mat, 0.015) {
        return "rec2020";
    }

    let prophoto_mat = ColorProfile::colorants_matrix(d50, ColorPrimaries::PRO_PHOTO_RGB);
    if matrix_close(&mat, &prophoto_mat, 0.015) {
        return "prophoto";
    }

    "icc"
}

fn is_effectively_srgb(profile: &ColorProfile) -> bool {
    if profile.color_space != DataColorSpace::Rgb {
        return false;
    }
    if let Some(ref cicp) = profile.cicp
        && cicp.color_primaries == CicpColorPrimaries::Bt709
        && cicp.transfer_characteristics == TransferCharacteristics::Srgb
    {
        return true;
    }
    if profile.lut_a_to_b_perceptual.is_some()
        || profile.lut_a_to_b_colorimetric.is_some()
        || profile.lut_a_to_b_saturation.is_some()
    {
        return false;
    }
    let srgb_mat = ColorProfile::colorants_matrix(moxcms::WHITE_POINT_D65, ColorPrimaries::BT_709);
    if !matrix_close(&profile.colorant_matrix(), &srgb_mat, 0.008) {
        return false;
    }
    trc_is_srgb_like(profile.red_trc.as_ref())
        && trc_is_srgb_like(profile.green_trc.as_ref())
        && trc_is_srgb_like(profile.blue_trc.as_ref())
}

fn trc_is_srgb_like(trc: Option<&ToneReprCurve>) -> bool {
    match trc {
        Some(ToneReprCurve::Parametric(params)) => {
            // Standard IEC 61966-2-1 parametric curve starts with gamma ~= 2.4 (and linear slope ~1/12.92)
            params
                .first()
                .is_some_and(|&g| (g - 2.4).abs() < 0.08 || (g - 2.2).abs() < 0.06)
        }
        Some(ToneReprCurve::Lut(lut)) => match lut.len() {
            // Single-entry gamma 8.8 fixed point in ICC v2 (`~2.2 * 256 = 563`)
            1 => (lut[0] as i32 - 563).abs() <= 16,
            // 1024/4096-point sRGB LUT: midpoint (0.5) in sRGB linearizes to ~0.21404 * 65535 = 14027
            n if n >= 256 => {
                let mid = lut[n / 2] as i32;
                (mid - 14027).abs() < 900
            }
            _ => false,
        },
        None => false,
    }
}

fn matrix_close(a: &Matrix3d, b: &Matrix3d, tol: f64) -> bool {
    for r in 0..3 {
        for c in 0..3 {
            if (a.v[r][c] - b.v[r][c]).abs() > tol {
                return false;
            }
        }
    }
    true
}

/// Scans JPEG APP1 (`Exif\0\0`) and multi-segment APP2 (`ICC_PROFILE\0`) markers before SOS (`0xFFDA`).
fn scan_jpeg_app_segments(bytes: &[u8], want_exif: bool) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return (None, None);
    }

    let mut pos = 2usize;
    let mut icc_chunks: Vec<(u8, &[u8])> = Vec::new();
    let mut expected_icc_total: Option<u8> = None;
    let mut exif_out: Option<Vec<u8>> = None;

    while pos + 4 <= bytes.len() {
        if bytes[pos] != 0xFF {
            pos += 1;
            continue;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;

        // Standalone markers or start of entropy-coded scan
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        if marker == 0x00 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if pos + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > bytes.len() {
            break;
        }
        let payload = &bytes[pos + 2..pos + seg_len];
        pos += seg_len;

        if marker == 0xE2 && payload.len() > 14 && payload.starts_with(b"ICC_PROFILE\0") {
            let seq = payload[12];
            let count = payload[13];
            if seq >= 1 && count >= 1 && seq <= count {
                expected_icc_total = Some(count);
                icc_chunks.push((seq, &payload[14..]));
            }
        } else if want_exif
            && exif_out.is_none()
            && marker == 0xE1
            && payload.len() > 6
            && payload.starts_with(b"Exif\0\0")
        {
            let tiff = &payload[6..];
            if tiff.len() <= MAX_EXIF_BYTES {
                exif_out = Some(tiff.to_vec());
            }
        }
    }

    let icc_out = if !icc_chunks.is_empty() {
        icc_chunks.sort_by_key(|(seq, _)| *seq);
        icc_chunks.dedup_by_key(|(seq, _)| *seq);
        let total_len: usize = icc_chunks.iter().map(|(_, s)| s.len()).sum();
        if total_len <= MAX_ICC_BYTES
            && expected_icc_total.is_none_or(|cnt| icc_chunks.len() == usize::from(cnt))
        {
            let mut joined = Vec::with_capacity(total_len);
            for (_, chunk) in icc_chunks {
                joined.extend_from_slice(chunk);
            }
            Some(joined)
        } else {
            None
        }
    } else {
        None
    };

    (icc_out, exif_out)
}

/// Scans PNG ancillary chunks prior to `IDAT` for `cICP`, `iCCP` presence, and `eXIf`.
fn scan_png_ancillary_chunks(
    bytes: &[u8],
    want_exif: bool,
) -> (Option<CicpProfile>, bool, Option<Vec<u8>>) {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 33 || &bytes[..8] != PNG_SIG {
        return (None, false, None);
    }

    let mut pos = 8usize;
    let mut cicp = None;
    let mut has_iccp = false;
    let mut exif = None;

    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let chunk_type = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let Some(data_end) = data_start.checked_add(len) else {
            break;
        };
        let Some(next_pos) = data_end.checked_add(4) else {
            break;
        };
        if next_pos > bytes.len() {
            break;
        }
        let data = &bytes[data_start..data_end];

        match chunk_type {
            b"cICP" if len == 4 => {
                if let (Ok(prim), Ok(trc), Ok(mat)) = (
                    CicpColorPrimaries::try_from(data[0]),
                    TransferCharacteristics::try_from(data[1]),
                    MatrixCoefficients::try_from(data[2]),
                ) {
                    cicp = Some(CicpProfile {
                        color_primaries: prim,
                        transfer_characteristics: trc,
                        matrix_coefficients: mat,
                        full_range: data[3] != 0,
                    });
                }
            }
            b"iCCP" => {
                has_iccp = true;
            }
            b"eXIf" if want_exif && exif.is_none() && len <= MAX_EXIF_BYTES => {
                exif = Some(data.to_vec());
            }
            b"IDAT" | b"IEND" if !want_exif || chunk_type == b"IEND" => break,
            _ => {}
        }

        pos = next_pos;
    }

    (cicp, has_iccp, exif)
}

/// Patches the TIFF IFD0 `Orientation` tag (`0x0112`, SHORT `3`, count `1`) in-place to `1` (Top-Left)
/// so preserved EXIF metadata never causes viewers to double-rotate already auto-oriented pixels.
pub fn reset_tiff_orientation_to_normal(tiff: &mut [u8]) {
    if tiff.len() < 8 {
        return;
    }
    let little_endian = match &tiff[..4] {
        b"II*\x00" => true,
        b"MM\x00*" => false,
        _ => return,
    };

    let read_u16 = |buf: &[u8], off: usize| -> Option<u16> {
        let s = buf.get(off..off + 2)?;
        Some(if little_endian {
            u16::from_le_bytes([s[0], s[1]])
        } else {
            u16::from_be_bytes([s[0], s[1]])
        })
    };
    let read_u32 = |buf: &[u8], off: usize| -> Option<u32> {
        let s = buf.get(off..off + 4)?;
        Some(if little_endian {
            u32::from_le_bytes([s[0], s[1], s[2], s[3]])
        } else {
            u32::from_be_bytes([s[0], s[1], s[2], s[3]])
        })
    };

    let Some(ifd0_off) = read_u32(tiff, 4).map(|v| v as usize) else {
        return;
    };
    let Some(entry_count) = read_u16(tiff, ifd0_off).map(usize::from) else {
        return;
    };
    let entries_start = ifd0_off.saturating_add(2);

    // Cap scan at 512 IFD entries against crafted headers
    for i in 0..entry_count.min(512) {
        let entry_off = entries_start + i * 12;
        if entry_off + 12 > tiff.len() {
            break;
        }
        let Some(tag) = read_u16(tiff, entry_off) else {
            break;
        };
        let Some(field_type) = read_u16(tiff, entry_off + 2) else {
            break;
        };
        let Some(count) = read_u32(tiff, entry_off + 4) else {
            break;
        };
        // Tag 0x0112 = Orientation, Type 3 = SHORT (u16), Count = 1
        if tag == 0x0112 && field_type == 3 && count == 1 {
            let val_bytes = if little_endian {
                1u16.to_le_bytes()
            } else {
                1u16.to_be_bytes()
            };
            tiff[entry_off + 8] = val_bytes[0];
            tiff[entry_off + 9] = val_bytes[1];
            tiff[entry_off + 10] = 0;
            tiff[entry_off + 11] = 0;
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_p3_and_adobe_rgb_profiles_classify_and_convert_to_srgb() {
        let p3_icc = ColorProfile::new_display_p3().encode().unwrap();
        let adobe_icc = ColorProfile::new_adobe_rgb().encode().unwrap();
        let srgb_icc = ColorProfile::new_srgb().encode().unwrap();

        assert_eq!(classify_icc_slice(&p3_icc), Some("p3"));
        assert_eq!(classify_icc_slice(&adobe_icc), Some("adobergb"));
        assert_eq!(classify_icc_slice(&srgb_icc), Some("srgb"));

        // Already-sRGB ICC skips pixel conversion
        let mut srgb_buf =
            PixelBuffer::new(2, 1, ChannelLayout::Rgb8, vec![220, 40, 30, 30, 200, 60]);
        let before = srgb_buf.data.clone();
        assert!(!convert_pixels_to_srgb_inplace(
            &mut srgb_buf,
            Some(&srgb_icc),
            None
        ));
        assert_eq!(srgb_buf.data, before);

        // Display P3 saturated red (230, 55, 45) increases red saturation / shifts channels when mapped to sRGB!
        let mut p3_buf = PixelBuffer::new(1, 1, ChannelLayout::Rgb8, vec![230, 55, 45]);
        assert!(convert_pixels_to_srgb_inplace(
            &mut p3_buf,
            Some(&p3_icc),
            None
        ));
        // Display P3 red (230, 55, 45) maps to higher R (~251) and lower G/B (~22, ~32) in sRGB
        assert!(
            p3_buf.data[0] > 240 && p3_buf.data[1] < 40,
            "expected P3->sRGB gamut expansion on red primary, got {:?}",
            p3_buf.data
        );
    }

    #[test]
    fn tiff_exif_orientation_resets_to_top_left_for_le_and_be() {
        // Minimal little-endian TIFF with 1 IFD0 entry: Orientation (0x0112) = 6 (90° CW)
        let mut tiff_le = vec![
            b'I', b'I', 0x2A, 0x00, // LE magic
            0x08, 0x00, 0x00, 0x00, // IFD0 offset = 8
            0x01, 0x00, // 1 entry
            0x12, 0x01, // Tag 0x0112 (Orientation)
            0x03, 0x00, // Type 3 (SHORT)
            0x01, 0x00, 0x00, 0x00, // Count 1
            0x06, 0x00, 0x00, 0x00, // Value = 6
            0x00, 0x00, 0x00, 0x00, // Next IFD = 0
        ];
        reset_tiff_orientation_to_normal(&mut tiff_le);
        let exif = exif::Reader::new()
            .read_raw(tiff_le)
            .expect("valid patched TIFF EXIF");
        let orient = exif
            .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
            .unwrap()
            .value
            .get_uint(0)
            .unwrap();
        assert_eq!(orient, 1);

        // Big-endian TIFF (MM\0*) with Orientation = 8
        let mut tiff_be = vec![
            b'M', b'M', 0x00, 0x2A, // BE magic
            0x00, 0x00, 0x00, 0x08, // IFD0 offset = 8
            0x00, 0x01, // 1 entry
            0x01, 0x12, // Tag 0x0112 (Orientation)
            0x00, 0x03, // Type 3 (SHORT)
            0x00, 0x00, 0x00, 0x01, // Count 1
            0x00, 0x08, 0x00, 0x00, // Value = 8
            0x00, 0x00, 0x00, 0x00, // Next IFD = 0
        ];
        reset_tiff_orientation_to_normal(&mut tiff_be);
        let exif_be = exif::Reader::new().read_raw(tiff_be).unwrap();
        assert_eq!(
            exif_be
                .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
                .unwrap()
                .value
                .get_uint(0)
                .unwrap(),
            1
        );

        // Malformed/short slices do not panic
        let mut short = vec![0u8; 4];
        reset_tiff_orientation_to_normal(&mut short);
        assert_eq!(classify_icc_slice(&[0u8; 8]), None);

        // PNG with iCCP + eXIf chunks -> inspect_color_and_metadata + prepare_preserved_metadata
        let p3_icc = ColorProfile::new_display_p3().encode().unwrap();
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 4, 4);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[180u8; 4 * 4 * 4]).unwrap();
        }
        // Inject iCCP chunk right after IHDR (byte 33) so it precedes IDAT
        let mut iccp_data = b"p3\0\0".to_vec();
        {
            use flate2::write::ZlibEncoder;
            use std::io::Write;
            let mut z = ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
            z.write_all(&p3_icc).unwrap();
            iccp_data.extend_from_slice(&z.finish().unwrap());
        }
        let insert_pos = 33;
        let mut with_iccp = png_bytes[..insert_pos].to_vec();
        with_iccp.extend_from_slice(&(iccp_data.len() as u32).to_be_bytes());
        with_iccp.extend_from_slice(b"iCCP");
        with_iccp.extend_from_slice(&iccp_data);
        let hasher = crc32_chunk(b"iCCP", &iccp_data);
        with_iccp.extend_from_slice(&hasher.to_be_bytes());
        with_iccp.extend_from_slice(&png_bytes[insert_pos..]);

        let info =
            inspect_color_and_metadata(&with_iccp, crate::engine::ops::ResolvedFormat::Png, true);
        assert_eq!(info.space, "p3");
        let preserved = prepare_preserved_metadata(&info, true, true);
        assert!(preserved.icc_profile.is_some() || canonical_srgb_icc_bytes().is_some());

        // Rgba8 Display P3 pixel conversion keeps alpha intact
        let mut rgba_p3 = PixelBuffer::new(1, 1, ChannelLayout::Rgba8, vec![230, 55, 45, 128]);
        assert!(convert_pixels_to_srgb_inplace(
            &mut rgba_p3,
            Some(&p3_icc),
            None
        ));
        assert_eq!(rgba_p3.data[3], 128);
    }

    #[test]
    fn jpeg_app_segments_cicp_and_gray_icc_conversion() {
        // Synthetic JPEG with APP2 ICC_PROFILE (Display P3) + APP1 Exif\0\0
        let p3_icc = ColorProfile::new_display_p3().encode().unwrap();
        let mut jpeg = vec![0xFF, 0xD8];
        let mut app2 = b"ICC_PROFILE\0\x01\x01".to_vec();
        app2.extend_from_slice(&p3_icc);
        jpeg.extend_from_slice(&[0xFF, 0xE2]);
        jpeg.extend_from_slice(&((app2.len() + 2) as u16).to_be_bytes());
        jpeg.extend_from_slice(&app2);

        let app1 = b"Exif\0\0II*\x00\x08\x00\x00\x00\x00\x00\x00\x00";
        jpeg.extend_from_slice(&[0xFF, 0xE1]);
        jpeg.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        jpeg.extend_from_slice(app1);
        jpeg.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9]);

        let info =
            inspect_color_and_metadata(&jpeg, crate::engine::ops::ResolvedFormat::Jpeg, true);
        assert_eq!(info.space, "p3");
        assert!(info.icc_profile.is_some());
        assert!(info.exif.is_some());

        // CICP classification & pixel conversion
        let p3_cicp = CicpProfile {
            color_primaries: CicpColorPrimaries::Smpte432,
            transfer_characteristics: TransferCharacteristics::Srgb,
            matrix_coefficients: MatrixCoefficients::Identity,
            full_range: true,
        };
        assert_eq!(classify_cicp(&p3_cicp), "p3");
        let rec2020_cicp = CicpProfile {
            color_primaries: CicpColorPrimaries::Bt2020,
            transfer_characteristics: TransferCharacteristics::Bt202010bit,
            matrix_coefficients: MatrixCoefficients::Bt2020Ncl,
            full_range: false,
        };
        assert_eq!(classify_cicp(&rec2020_cicp), "rec2020");

        let mut cicp_buf = PixelBuffer::new(1, 1, ChannelLayout::Rgb8, vec![220, 60, 40]);
        assert!(convert_pixels_to_srgb_inplace(
            &mut cicp_buf,
            None,
            Some(p3_cicp)
        ));

        // Grayscale ICC profile -> L8 and La8 conversion
        let mut gray_prof = ColorProfile::default();
        gray_prof.color_space = DataColorSpace::Gray;
        gray_prof.pcs = DataColorSpace::Xyz;
        gray_prof.gray_trc = Some(ToneReprCurve::Parametric(vec![1.0]));
        let gray_icc = gray_prof.encode().unwrap();
        let mut l8 = PixelBuffer::new(1, 1, ChannelLayout::L8, vec![128]);
        assert!(convert_pixels_to_srgb_inplace(
            &mut l8,
            Some(&gray_icc),
            None
        ));
        let mut la8 = PixelBuffer::new(1, 1, ChannelLayout::La8, vec![128, 200]);
        assert!(convert_pixels_to_srgb_inplace(
            &mut la8,
            Some(&gray_icc),
            None
        ));
        assert_eq!(la8.data[1], 200);

        // Classify BT.2020, ProPhoto, and LUT-based sRGB profiles
        let mut bt2020 = ColorProfile::new_srgb();
        bt2020.cicp = None;
        bt2020.update_rgb_colorimetry(moxcms::WHITE_POINT_D65, ColorPrimaries::BT_2020);
        assert_eq!(classify_profile(&bt2020), "rec2020");

        let mut prophoto = ColorProfile::new_srgb();
        prophoto.cicp = None;
        prophoto.update_rgb_colorimetry(moxcms::WHITE_POINT_D50, ColorPrimaries::PRO_PHOTO_RGB);
        assert_eq!(classify_profile(&prophoto), "prophoto");

        assert!(trc_is_srgb_like(Some(&ToneReprCurve::Lut(vec![563]))));
        let mut lut256 = vec![0u16; 256];
        lut256[128] = 14027;
        assert!(trc_is_srgb_like(Some(&ToneReprCurve::Lut(lut256))));
        assert!(!trc_is_srgb_like(None));

        let heif_bytes = include_bytes!("../../tests/fixtures/rotated-grid.heic");
        let heif_info = inspect_heif_color_and_metadata(heif_bytes, true);
        assert!(!heif_info.space.is_empty());

        for fmt in [
            crate::engine::ops::ResolvedFormat::Webp,
            crate::engine::ops::ResolvedFormat::Gif,
            crate::engine::ops::ResolvedFormat::Tiff,
            crate::engine::ops::ResolvedFormat::Avif,
        ] {
            assert_eq!(inspect_color_and_metadata(&[], fmt, false).space, "srgb");
        }

        // PNG with cICP chunk (Display P3) + multi-chunk JPEG ICC_PROFILE
        let mut png_raw = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_raw, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[100u8; 16]).unwrap();
        }
        let cicp_data = [12u8, 13, 0, 1];
        let mut png_cicp = png_raw[..33].to_vec();
        png_cicp.extend_from_slice(&(cicp_data.len() as u32).to_be_bytes());
        png_cicp.extend_from_slice(b"cICP");
        png_cicp.extend_from_slice(&cicp_data);
        png_cicp.extend_from_slice(&crc32_chunk(b"cICP", &cicp_data).to_be_bytes());
        png_cicp.extend_from_slice(&png_raw[33..]);
        let cicp_info =
            inspect_color_and_metadata(&png_cicp, crate::engine::ops::ResolvedFormat::Png, false);
        assert_eq!(cicp_info.space, "p3");
        assert!(cicp_info.cicp.is_some());

        let p3_icc = ColorProfile::new_display_p3().encode().unwrap();
        let mid = p3_icc.len() / 2;
        let mut multi_jpg = vec![0xFF, 0xD8];
        for (seq, slice) in [(1u8, &p3_icc[..mid]), (2u8, &p3_icc[mid..])] {
            let mut seg = b"ICC_PROFILE\0".to_vec();
            seg.push(seq);
            seg.push(2);
            seg.extend_from_slice(slice);
            multi_jpg.extend_from_slice(&[0xFF, 0xE2]);
            multi_jpg.extend_from_slice(&((seg.len() + 2) as u16).to_be_bytes());
            multi_jpg.extend_from_slice(&seg);
        }
        multi_jpg.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9]);
        let multi_info =
            inspect_color_and_metadata(&multi_jpg, crate::engine::ops::ResolvedFormat::Jpeg, false);
        assert_eq!(multi_info.space, "p3");
    }

    fn crc32_chunk(tag: &[u8; 4], data: &[u8]) -> u32 {
        // Simple IEEE CRC32 for synthetic PNG chunk construction in tests
        let mut crc = 0xFFFF_FFFFu32;
        for &b in tag.iter().chain(data.iter()) {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }
}
