use crate::engine::buffer::{ChannelLayout, PixelBuffer};
use crate::engine::color;
use crate::error::AppError;
use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::{
    DAV1D_MC_BT601, DAV1D_MC_BT709, DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420,
    DAV1D_PIXEL_LAYOUT_I422, DAV1D_PIXEL_LAYOUT_I444,
};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib::{
    dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_get_picture,
    dav1d_open, dav1d_picture_unref, dav1d_send_data,
};
use std::io::Cursor;
use std::mem::MaybeUninit;
use std::ptr::NonNull;

pub(crate) struct AvifHeaderInfo {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub has_alpha: bool,
    pub space: &'static str,
}

/// Returns `true` if `bytes` has an AVIF ISO-BMFF major brand (`avif` or `avis`).
pub fn looks_like_avif(bytes: &[u8]) -> bool {
    matches!(bytes.get(4..12), Some(b"ftypavif" | b"ftypavis"))
}

/// Validates that every ISO-BMFF box header in `slice` fits within `slice.len()`,
/// preventing crafted 32/64-bit box sizes from triggering multi-gigabyte allocations in `avif-parse`.
fn validate_isobmff_box_bounds(slice: &[u8], depth: u8) -> Result<(), AppError> {
    if depth > 16 {
        return Err(AppError::Processing("ISO-BMFF box nesting too deep".into()));
    }
    let mut offset = 0usize;
    while offset < slice.len() {
        let remaining = slice.len() - offset;
        if remaining < 8 {
            return Err(AppError::Processing("truncated ISO-BMFF box header".into()));
        }
        let size32 = u32::from_be_bytes([
            slice[offset],
            slice[offset + 1],
            slice[offset + 2],
            slice[offset + 3],
        ]);
        let box_type = &slice[offset + 4..offset + 8];
        let (box_len, header_len) = match size32 {
            0 => (remaining, 8usize),
            1 => {
                if remaining < 16 {
                    return Err(AppError::Processing(
                        "truncated 64-bit ISO-BMFF box header".into(),
                    ));
                }
                let size64 = u64::from_be_bytes([
                    slice[offset + 8],
                    slice[offset + 9],
                    slice[offset + 10],
                    slice[offset + 11],
                    slice[offset + 12],
                    slice[offset + 13],
                    slice[offset + 14],
                    slice[offset + 15],
                ]);
                let len = usize::try_from(size64)
                    .map_err(|_| AppError::Processing("oversized 64-bit ISO-BMFF box".into()))?;
                if len < 16 {
                    return Err(AppError::Processing(
                        "invalid 64-bit ISO-BMFF box size".into(),
                    ));
                }
                (len, 16usize)
            }
            2..=7 => {
                return Err(AppError::Processing("invalid ISO-BMFF box size".into()));
            }
            n => (n as usize, 8usize),
        };
        if box_len > remaining {
            return Err(AppError::Processing(
                "ISO-BMFF box size exceeds container payload".into(),
            ));
        }
        let payload = &slice[offset + header_len..offset + box_len];
        match box_type {
            b"meta" if payload.len() >= 4 => {
                validate_isobmff_box_bounds(&payload[4..], depth + 1)?;
            }
            b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"iprp" | b"ipco" | b"iref"
            | b"dinf" => {
                validate_isobmff_box_bounds(payload, depth + 1)?;
            }
            _ => {}
        }
        offset += box_len;
    }
    Ok(())
}

fn parse_avif_checked(bytes: &[u8]) -> Result<avif_parse::AvifData, AppError> {
    validate_isobmff_box_bounds(bytes, 0)?;
    avif_parse::read_avif(&mut Cursor::new(bytes))
        .map_err(|e| AppError::Processing(format!("failed to parse AVIF container: {e}")))
}

/// Parses AVIF container and AV1 sequence header metadata without decoding AV1 tiles.
pub(crate) fn sniff_avif_header(bytes: &[u8]) -> Result<AvifHeaderInfo, AppError> {
    let avif = parse_avif_checked(bytes)?;
    let primary = avif
        .primary_item_metadata()
        .map_err(|e| AppError::Processing(format!("failed to parse AV1 header: {e}")))?;
    let has_alpha = avif.alpha_item.is_some();
    let channels = if primary.monochrome {
        1 + u8::from(has_alpha)
    } else {
        3 + u8::from(has_alpha)
    };
    let color_info = color::inspect_heif_color_and_metadata(bytes, false);

    Ok(AvifHeaderInfo {
        width: primary.max_frame_width.get(),
        height: primary.max_frame_height.get(),
        channels,
        has_alpha,
        space: color_info.space,
    })
}

struct Dav1dGuard(Option<Dav1dContext>);

impl Drop for Dav1dGuard {
    fn drop(&mut self) {
        if self.0.is_some() {
            // SAFETY: `self.0` is a valid context returned by `dav1d_open`.
            unsafe { dav1d_close(NonNull::new(&mut self.0)) };
        }
    }
}

struct PictureGuard(Dav1dPicture);

impl Drop for PictureGuard {
    fn drop(&mut self) {
        // SAFETY: `self.0` was populated by `dav1d_get_picture`.
        unsafe { dav1d_picture_unref(NonNull::new(&mut self.0)) };
    }
}

fn decode_av1_picture(obu: &[u8], max_pixels: u64) -> Result<PictureGuard, AppError> {
    // SAFETY: `dav1d_default_settings` initializes the `Dav1dSettings` struct.
    let mut settings = unsafe {
        let mut s = MaybeUninit::<Dav1dSettings>::uninit();
        dav1d_default_settings(NonNull::new_unchecked(s.as_mut_ptr()));
        s.assume_init()
    };
    settings.n_threads = 1;
    settings.max_frame_delay = 1;
    settings.frame_size_limit = u32::try_from(max_pixels).unwrap_or(u32::MAX);

    let mut ctx_opt: Option<Dav1dContext> = None;
    // SAFETY: `ctx_opt` receives the opened decoder handle.
    let rc = unsafe { dav1d_open(NonNull::new(&mut ctx_opt), NonNull::new(&mut settings)) };
    if rc.0 < 0 || ctx_opt.is_none() {
        return Err(AppError::Processing(format!("rav1d open failed: {}", rc.0)));
    }
    let guard = Dav1dGuard(ctx_opt);
    let ctx = guard.0.expect("ctx checked above");

    if obu.is_empty() {
        return Err(AppError::Processing("empty AV1 OBU payload".into()));
    }
    let mut data = Dav1dData::default();
    // SAFETY: `dav1d_data_create` allocates `obu.len()` bytes owned by `data`.
    let dst_ptr = unsafe { dav1d_data_create(NonNull::new(&mut data), obu.len()) };
    if dst_ptr.is_null() {
        return Err(AppError::Processing("rav1d data allocation failed".into()));
    }
    // SAFETY: `dst_ptr` points to `obu.len()` writable bytes.
    unsafe { std::ptr::copy_nonoverlapping(obu.as_ptr(), dst_ptr, obu.len()) };

    // SAFETY: `ctx` and `data` are valid.
    let send_rc = unsafe { dav1d_send_data(Some(ctx), NonNull::new(&mut data)) };
    if send_rc.0 < 0 {
        // SAFETY: unref remaining `data` if `dav1d_send_data` did not consume it.
        unsafe { dav1d_data_unref(NonNull::new(&mut data)) };
        return Err(AppError::Processing(format!(
            "rav1d send_data failed: {}",
            send_rc.0
        )));
    }

    let mut pic = Dav1dPicture::default();
    // SAFETY: `ctx` is valid and `pic` receives the decoded frame.
    let mut get_rc = unsafe { dav1d_get_picture(Some(ctx), NonNull::new(&mut pic)) };
    if get_rc.0 < 0 {
        // Flush any buffered picture by sending an empty packet.
        let mut flush_data = Dav1dData::default();
        // SAFETY: sending empty `Dav1dData` flushes buffered frames.
        let _ = unsafe { dav1d_send_data(Some(ctx), NonNull::new(&mut flush_data)) };
        // SAFETY: `ctx` is valid and `pic` receives the flushed frame.
        get_rc = unsafe { dav1d_get_picture(Some(ctx), NonNull::new(&mut pic)) };
    }
    if get_rc.0 < 0 {
        return Err(AppError::Processing(format!(
            "rav1d get_picture failed: {}",
            get_rc.0
        )));
    }
    Ok(PictureGuard(pic))
}

#[inline]
fn read_sample_u8(plane: *const u8, stride: isize, x: usize, y: usize, bpc: i32) -> u8 {
    // SAFETY: caller ensures `(x, y)` is within plane dimensions and `stride` is valid.
    unsafe {
        let row_ptr = plane.offset(y as isize * stride);
        if bpc <= 8 {
            *row_ptr.add(x)
        } else {
            let sample = *(row_ptr as *const u16).add(x);
            (sample >> (bpc - 8)).min(255) as u8
        }
    }
}

fn picture_to_rgb_or_luma(pic: &Dav1dPicture) -> Result<PixelBuffer, AppError> {
    let w = u32::try_from(pic.p.w)
        .map_err(|_| AppError::Processing("invalid negative AVIF width".into()))?;
    let h = u32::try_from(pic.p.h)
        .map_err(|_| AppError::Processing("invalid negative AVIF height".into()))?;
    let bpc = pic.p.bpc;
    let y_ptr = pic.data[0]
        .ok_or_else(|| AppError::Processing("missing AVIF Y plane".into()))?
        .as_ptr() as *const u8;
    let y_stride = pic.stride[0];

    if pic.p.layout == DAV1D_PIXEL_LAYOUT_I400 {
        let mut buf = PixelBuffer::allocate(w, h, ChannelLayout::L8);
        for y in 0..h as usize {
            for x in 0..w as usize {
                buf.data[y * w as usize + x] = read_sample_u8(y_ptr, y_stride, x, y, bpc);
            }
        }
        return Ok(buf);
    }

    let u_ptr = pic.data[1]
        .ok_or_else(|| AppError::Processing("missing AVIF U plane".into()))?
        .as_ptr() as *const u8;
    let v_ptr = pic.data[2]
        .ok_or_else(|| AppError::Processing("missing AVIF V plane".into()))?
        .as_ptr() as *const u8;
    let uv_stride = pic.stride[1];

    let (shift_x, shift_y) = match pic.p.layout {
        DAV1D_PIXEL_LAYOUT_I420 => (1usize, 1usize),
        DAV1D_PIXEL_LAYOUT_I422 => (1usize, 0usize),
        DAV1D_PIXEL_LAYOUT_I444 => (0usize, 0usize),
        other => {
            return Err(AppError::Processing(format!(
                "unsupported AVIF pixel layout: {other}"
            )));
        }
    };

    let (full_range, is_bt709) = pic
        .seq_hdr
        .map(|hdr| {
            // SAFETY: `seq_hdr` is valid for the lifetime of `Dav1dPicture`.
            let seq = unsafe { hdr.as_ref() };
            (
                seq.color_range != 0,
                seq.mtrx == DAV1D_MC_BT709 && seq.mtrx != DAV1D_MC_BT601,
            )
        })
        .unwrap_or((false, true));

    let mut buf = PixelBuffer::allocate(w, h, ChannelLayout::Rgb8);
    let (kr, kb) = if is_bt709 {
        (0.2126f32, 0.0722f32)
    } else {
        (0.299f32, 0.114f32)
    };
    let kg = 1.0 - kr - kb;

    for y in 0..h as usize {
        let uv_y = y >> shift_y;
        for x in 0..w as usize {
            let uv_x = x >> shift_x;
            let y_val = f32::from(read_sample_u8(y_ptr, y_stride, x, y, bpc));
            let u_val = f32::from(read_sample_u8(u_ptr, uv_stride, uv_x, uv_y, bpc));
            let v_val = f32::from(read_sample_u8(v_ptr, uv_stride, uv_x, uv_y, bpc));

            let (yf, cb, cr) = if full_range {
                (y_val, u_val - 128.0, v_val - 128.0)
            } else {
                (
                    (y_val - 16.0) * (255.0 / 219.0),
                    (u_val - 128.0) * (255.0 / 224.0),
                    (v_val - 128.0) * (255.0 / 224.0),
                )
            };

            let r = yf + 2.0 * (1.0 - kr) * cr;
            let b = yf + 2.0 * (1.0 - kb) * cb;
            let g = yf - (2.0 * kr * (1.0 - kr) / kg) * cr - (2.0 * kb * (1.0 - kb) / kg) * cb;

            let idx = (y * w as usize + x) * 3;
            buf.data[idx] = r.round().clamp(0.0, 255.0) as u8;
            buf.data[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            buf.data[idx + 2] = b.round().clamp(0.0, 255.0) as u8;
        }
    }

    Ok(buf)
}

/// Decodes a still AVIF image (8/10/12-bit, with optional alpha) into a sRGB `PixelBuffer`.
pub(crate) fn decode_avif(
    bytes: &[u8],
    sniffed_space: &'static str,
    max_alloc_bytes: u64,
) -> Result<PixelBuffer, AppError> {
    let avif = parse_avif_checked(bytes)?;
    let max_pixels = max_alloc_bytes / 4;
    let color_pic = decode_av1_picture(&avif.primary_item, max_pixels)?;
    let mut buf = picture_to_rgb_or_luma(&color_pic.0)?;

    if let Some(ref alpha_obu) = avif.alpha_item {
        let alpha_pic = decode_av1_picture(alpha_obu, max_pixels)?;
        let aw = u32::try_from(alpha_pic.0.p.w).unwrap_or(0);
        let ah = u32::try_from(alpha_pic.0.p.h).unwrap_or(0);
        if aw == buf.width
            && ah == buf.height
            && let Some(a_nonnull) = alpha_pic.0.data[0]
        {
            let a_ptr = a_nonnull.as_ptr() as *const u8;
            let a_stride = alpha_pic.0.stride[0];
            let a_bpc = alpha_pic.0.p.bpc;
            let w = buf.width as usize;
            let h = buf.height as usize;

            if buf.layout == ChannelLayout::L8 {
                let mut la = Vec::with_capacity(w * h * 2);
                for y in 0..h {
                    for x in 0..w {
                        let l = buf.data[y * w + x];
                        let a = read_sample_u8(a_ptr, a_stride, x, y, a_bpc);
                        let l_out = if avif.premultiplied_alpha && a > 0 {
                            ((u16::from(l) * 255) / u16::from(a)).min(255) as u8
                        } else {
                            l
                        };
                        la.push(l_out);
                        la.push(a);
                    }
                }
                buf = PixelBuffer::new(buf.width, buf.height, ChannelLayout::La8, la);
            } else {
                let mut rgba = Vec::with_capacity(w * h * 4);
                for y in 0..h {
                    for x in 0..w {
                        let idx = (y * w + x) * 3;
                        let a = read_sample_u8(a_ptr, a_stride, x, y, a_bpc);
                        for c in 0..3 {
                            let v = buf.data[idx + c];
                            let v_out = if avif.premultiplied_alpha && a > 0 {
                                ((u16::from(v) * 255) / u16::from(a)).min(255) as u8
                            } else {
                                v
                            };
                            rgba.push(v_out);
                        }
                        rgba.push(a);
                    }
                }
                buf = PixelBuffer::new(buf.width, buf.height, ChannelLayout::Rgba8, rgba);
            }
        }
    }

    if sniffed_space != "srgb" {
        let info = color::inspect_heif_color_and_metadata(bytes, false);
        let _ =
            color::convert_pixels_to_srgb_inplace(&mut buf, info.icc_profile.as_deref(), info.cicp);
    }

    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::decode::{InputFormat, decode_pixels, sniff_header};
    use crate::engine::ops::ResolvedFormat;

    #[test]
    fn avif_roundtrip_rgb_and_rgba_and_bomb_guard() {
        let w = 16usize;
        let h = 16usize;
        let pixels: Vec<ravif::RGBA8> = (0..(w * h))
            .map(|i| {
                ravif::RGBA8::new(
                    (i * 11) as u8,
                    (i * 7) as u8,
                    200,
                    if i < 64 { 128 } else { 255 },
                )
            })
            .collect();
        let encoded = ravif::Encoder::new()
            .with_quality(80.0)
            .with_speed(8)
            .encode_rgba(ravif::Img::new(&pixels, w, h))
            .unwrap();

        assert!(looks_like_avif(&encoded.avif_file));
        let meta = sniff_header(&encoded.avif_file, 8192, 64_000_000).unwrap();
        assert_eq!(meta.format, InputFormat::Encodable(ResolvedFormat::Avif));
        assert_eq!((meta.width, meta.height), (16, 16));
        assert!(meta.has_alpha);

        let decoded = decode_pixels(&encoded.avif_file, &meta, None, 16 * 1024 * 1024).unwrap();
        assert_eq!((decoded.width, decoded.height), (16, 16));
        assert_eq!(decoded.layout, ChannelLayout::Rgba8);

        let bomb = sniff_header(&encoded.avif_file, 8, 100);
        assert!(matches!(bomb, Err(AppError::ImageBomb(_))));
    }

    #[test]
    fn avif_decodes_rgb_10bit_premultiplied_and_errors() {
        let w = 8usize;
        let h = 8usize;
        let rgb_pixels: Vec<ravif::RGB8> = (0..(w * h))
            .map(|i| ravif::RGB8::new((i * 17) as u8, 120, 40))
            .collect();
        let encoded_rgb = ravif::Encoder::new()
            .with_quality(80.0)
            .with_speed(8)
            .with_bit_depth(ravif::BitDepth::Ten)
            .encode_rgb(ravif::Img::new(&rgb_pixels, w, h))
            .unwrap();
        let hdr = sniff_avif_header(&encoded_rgb.avif_file).unwrap();
        assert_eq!((hdr.width, hdr.height, hdr.has_alpha), (8, 8, false));
        let buf = decode_avif(&encoded_rgb.avif_file, hdr.space, 8 * 1024 * 1024).unwrap();
        assert_eq!(buf.layout, ChannelLayout::Rgb8);

        let rgba_pixels: Vec<ravif::RGBA8> = (0..(w * h))
            .map(|i| ravif::RGBA8::new(100, 150, 200, if i < 16 { 64 } else { 255 }))
            .collect();
        let encoded_premul = ravif::Encoder::new()
            .with_quality(80.0)
            .with_speed(8)
            .with_alpha_color_mode(ravif::AlphaColorMode::Premultiplied)
            .encode_rgba(ravif::Img::new(&rgba_pixels, w, h))
            .unwrap();
        let buf_premul = decode_avif(&encoded_premul.avif_file, "srgb", 8 * 1024 * 1024).unwrap();
        assert_eq!(buf_premul.layout, ChannelLayout::Rgba8);

        // Full-range RGB (I444) AVIF decode
        let encoded_rgb_full = ravif::Encoder::new()
            .with_quality(80.0)
            .with_speed(8)
            .with_internal_color_model(ravif::ColorModel::RGB)
            .encode_rgb(ravif::Img::new(&rgb_pixels, w, h))
            .unwrap();
        let buf_full = decode_avif(&encoded_rgb_full.avif_file, "srgb", 8 * 1024 * 1024).unwrap();
        assert_eq!(buf_full.layout, ChannelLayout::Rgb8);

        // 10-bit RGBA AVIF decode (exercises 10-bit alpha read_sample_u8) + corrupt OBU errors
        let encoded_10_rgba = ravif::Encoder::new()
            .with_quality(80.0)
            .with_speed(8)
            .with_bit_depth(ravif::BitDepth::Ten)
            .encode_rgba(ravif::Img::new(&rgba_pixels, w, h))
            .unwrap();
        let buf_10_rgba = decode_avif(&encoded_10_rgba.avif_file, "srgb", 8 * 1024 * 1024).unwrap();
        assert_eq!(buf_10_rgba.layout, ChannelLayout::Rgba8);

        assert!(sniff_avif_header(b"not-avif").is_err());
        // Regression test for cargo-fuzz OOM reproducer: forged 4.29 GiB `ftyp` box size
        let oom_repro = [
            255, 255, 249, 64, 102, 116, 121, 112, 97, 118, 105, 115, 0, 0, 9, 9, 78,
        ];
        assert!(looks_like_avif(&oom_repro));
        assert!(sniff_avif_header(&oom_repro).is_err());
        assert!(decode_avif(&oom_repro, "srgb", 1024 * 1024).is_err());
        assert!(decode_avif(b"not-avif", "srgb", 1024 * 1024).is_err());
        assert!(decode_av1_picture(&[], 1024).is_err());
        assert!(decode_av1_picture(&[0xFF, 0x00, 0x01, 0x02], 1024).is_err());
    }
}
