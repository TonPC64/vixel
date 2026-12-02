use bytes::Bytes;
use std::cell::RefCell;

/// Retention cap per worker thread scratch buffer (16 MiB).
/// Larger buffers are freed right after the request so rare huge images never bloat idle RSS.
const MAX_SCRATCH_RETENTION_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelLayout {
    L8,
    La8,
    Rgb8,
    Rgba8,
}

impl ChannelLayout {
    #[inline]
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::L8 => 1,
            Self::La8 => 2,
            Self::Rgb8 => 3,
            Self::Rgba8 => 4,
        }
    }

    #[inline]
    pub const fn has_alpha(self) -> bool {
        matches!(self, Self::La8 | Self::Rgba8)
    }

    #[inline]
    pub const fn channels(self) -> u8 {
        self.bytes_per_pixel() as u8
    }
}

/// Compact native-channel pixel buffer that avoids blind RGBA8 expansion.
#[derive(Debug, Clone)]
pub struct PixelBuffer {
    pub width: u32,
    pub height: u32,
    pub layout: ChannelLayout,
    pub data: Vec<u8>,
}

impl PixelBuffer {
    pub fn new(width: u32, height: u32, layout: ChannelLayout, data: Vec<u8>) -> Self {
        debug_assert_eq!(
            data.len(),
            (width as usize) * (height as usize) * layout.bytes_per_pixel()
        );
        Self {
            width,
            height,
            layout,
            data,
        }
    }

    pub fn allocate(width: u32, height: u32, layout: ChannelLayout) -> Self {
        let len = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(layout.bytes_per_pixel());
        Self {
            width,
            height,
            layout,
            data: vec![0u8; len],
        }
    }

    #[inline]
    pub fn byte_len(&self) -> usize {
        self.data.len()
    }

    /// Promotes buffer to `Rgba8` only when alpha compositing is needed.
    pub fn ensure_rgba8(&mut self) {
        let px_count = (self.width as usize) * (self.height as usize);
        match self.layout {
            ChannelLayout::Rgba8 => {}
            ChannelLayout::Rgb8 => {
                let mut out = Vec::with_capacity(px_count * 4);
                for rgb in self.data.as_chunks::<3>().0 {
                    out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                }
                self.data = out;
                self.layout = ChannelLayout::Rgba8;
            }
            ChannelLayout::L8 => {
                let mut out = Vec::with_capacity(px_count * 4);
                for &l in &self.data {
                    out.extend_from_slice(&[l, l, l, 255]);
                }
                self.data = out;
                self.layout = ChannelLayout::Rgba8;
            }
            ChannelLayout::La8 => {
                let mut out = Vec::with_capacity(px_count * 4);
                for la in self.data.as_chunks::<2>().0 {
                    out.extend_from_slice(&[la[0], la[0], la[0], la[1]]);
                }
                self.data = out;
                self.layout = ChannelLayout::Rgba8;
            }
        }
    }

    /// Flattens alpha against white (255) into 3-byte `Rgb8` or 1-byte `L8` for JPEG encoding.
    pub fn flatten_alpha_for_opaque_target(&mut self) {
        match self.layout {
            ChannelLayout::L8 | ChannelLayout::Rgb8 => {}
            ChannelLayout::La8 => {
                let px_count = (self.width as usize) * (self.height as usize);
                let mut out = Vec::with_capacity(px_count);
                for la in self.data.as_chunks::<2>().0 {
                    let a = la[1] as u16;
                    let v = ((la[0] as u16 * a) + 255 * (255 - a) + 127) / 255;
                    out.push(v as u8);
                }
                self.data = out;
                self.layout = ChannelLayout::L8;
            }
            ChannelLayout::Rgba8 => {
                let px_count = (self.width as usize) * (self.height as usize);
                let mut out = Vec::with_capacity(px_count * 3);
                for rgba in self.data.as_chunks::<4>().0 {
                    let a = rgba[3] as u16;
                    let inv = 255 - a;
                    let r = ((rgba[0] as u16 * a) + 255 * inv + 127) / 255;
                    let g = ((rgba[1] as u16 * a) + 255 * inv + 127) / 255;
                    let b = ((rgba[2] as u16 * a) + 255 * inv + 127) / 255;
                    out.extend_from_slice(&[r as u8, g as u8, b as u8]);
                }
                self.data = out;
                self.layout = ChannelLayout::Rgb8;
            }
        }
    }

    /// Converts buffer to `Rgb8` if `L8` (for encoders like `ravif` that expect RGB/RGBA).
    pub fn ensure_rgb_or_rgba(&mut self) {
        let px_count = (self.width as usize) * (self.height as usize);
        match self.layout {
            ChannelLayout::Rgb8 | ChannelLayout::Rgba8 => {}
            ChannelLayout::L8 => {
                let mut out = Vec::with_capacity(px_count * 3);
                for &l in &self.data {
                    out.extend_from_slice(&[l, l, l]);
                }
                self.data = out;
                self.layout = ChannelLayout::Rgb8;
            }
            ChannelLayout::La8 => self.ensure_rgba8(),
        }
    }
}

thread_local! {
    static ENCODE_SCRATCH: RefCell<Vec<u8>> = RefCell::new(Vec::with_capacity(256 * 1024));
}

/// Borrows the worker thread's reusable encode buffer and returns an owned `Bytes` payload.
pub fn encode_with_scratch<F, E>(estimated_cap: usize, f: F) -> Result<Bytes, E>
where
    F: FnOnce(&mut Vec<u8>) -> Result<(), E>,
{
    ENCODE_SCRATCH.with(|cell| {
        let mut buf = cell.borrow_mut();
        buf.clear();
        let cur_cap = buf.capacity();
        if cur_cap < estimated_cap {
            buf.reserve(estimated_cap - cur_cap);
        }
        let res = f(&mut buf);
        let out = match res {
            Ok(()) => Ok(Bytes::copy_from_slice(&buf)),
            Err(e) => Err(e),
        };
        if buf.capacity() > MAX_SCRATCH_RETENTION_BYTES {
            *buf = Vec::with_capacity(256 * 1024);
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_channel_layout_promotion_and_alpha_flattening() {
        let mut l8 = PixelBuffer::new(2, 1, ChannelLayout::L8, vec![50, 200]);
        assert!(!l8.layout.has_alpha());
        l8.ensure_rgba8();
        assert_eq!(l8.layout, ChannelLayout::Rgba8);
        assert_eq!(l8.data, vec![50, 50, 50, 255, 200, 200, 200, 255]);

        // Transparent RGBA pixel (alpha=0) flattens to white (255,255,255); opaque stays unchanged
        let mut rgba = PixelBuffer::new(
            2,
            1,
            ChannelLayout::Rgba8,
            vec![10, 20, 30, 0, 10, 20, 30, 255],
        );
        rgba.flatten_alpha_for_opaque_target();
        assert_eq!(rgba.layout, ChannelLayout::Rgb8);
        assert_eq!(rgba.data, vec![255, 255, 255, 10, 20, 30]);
    }

    #[test]
    fn test_encode_scratch_arena_reuses_and_bounds_oversized_buffers() {
        let small = encode_with_scratch::<_, ()>(1024, |buf| {
            buf.extend_from_slice(b"vixel");
            Ok(())
        })
        .unwrap();
        assert_eq!(&small[..], b"vixel");

        // Allocate >16 MiB and ensure subsequent call still works cleanly after shrink
        let _big = encode_with_scratch::<_, ()>(18 * 1024 * 1024, |buf| {
            buf.extend_from_slice(&[1u8; 64]);
            Ok(())
        })
        .unwrap();

        let after = encode_with_scratch::<_, ()>(512, |buf| {
            assert!(buf.capacity() <= MAX_SCRATCH_RETENTION_BYTES);
            buf.extend_from_slice(b"ok");
            Ok(())
        })
        .unwrap();
        assert_eq!(&after[..], b"ok");
    }
}
