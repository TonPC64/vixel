use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    Auto,
    Jpeg,
    Png,
    Webp,
    Avif,
    Gif,
    Tiff,
    Blurhash,
    Thumbhash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResolvedFormat {
    Jpeg,
    Png,
    Webp,
    Avif,
    Gif,
    Tiff,
    Blurhash,
    Thumbhash,
}

impl ResolvedFormat {
    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Webp => "image/webp",
            Self::Avif => "image/avif",
            Self::Gif => "image/gif",
            Self::Tiff => "image/tiff",
            Self::Blurhash | Self::Thumbhash => "text/plain; charset=utf-8",
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Avif => "avif",
            Self::Gif => "gif",
            Self::Tiff => "tiff",
            Self::Blurhash => "blurhash",
            Self::Thumbhash => "thumbhash",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "png" => Some(Self::Png),
            "webp" => Some(Self::Webp),
            "avif" => Some(Self::Avif),
            "gif" => Some(Self::Gif),
            "tif" | "tiff" => Some(Self::Tiff),
            "blurhash" => Some(Self::Blurhash),
            "thumbhash" => Some(Self::Thumbhash),
            _ => None,
        }
    }
}

impl OutputFormat {
    pub fn from_name(s: &str) -> Option<Self> {
        if s.eq_ignore_ascii_case("auto") {
            return Some(Self::Auto);
        }
        ResolvedFormat::from_name(s).map(Self::from)
    }
}

impl From<ResolvedFormat> for OutputFormat {
    fn from(r: ResolvedFormat) -> Self {
        match r {
            ResolvedFormat::Jpeg => Self::Jpeg,
            ResolvedFormat::Png => Self::Png,
            ResolvedFormat::Webp => Self::Webp,
            ResolvedFormat::Avif => Self::Avif,
            ResolvedFormat::Gif => Self::Gif,
            ResolvedFormat::Tiff => Self::Tiff,
            ResolvedFormat::Blurhash => Self::Blurhash,
            ResolvedFormat::Thumbhash => Self::Thumbhash,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FitMode {
    /// Resize & center/gravity crop to fill exact box (`fill` / `crop`)
    #[default]
    Cover,
    /// Resize preserving aspect ratio to fit within box (`fit`)
    Contain,
    /// Resize to fit within box and pad remaining area with background color (`pad`)
    Pad,
    /// Entropy + Sobel edge-guided cover crop (`smart`)
    Smart,
    /// Stretch to exact dimensions ignoring aspect ratio
    Exact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Gravity {
    #[default]
    Center,
    North,
    South,
    East,
    West,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
    /// Normalized focal point in basis points (`0..=10_000` for `0.0..=1.0`) so `Gravity` stays `Copy + Eq + Hash`.
    FocalPoint {
        x_bps: u16,
        y_bps: u16,
    },
}

impl Serialize for Gravity {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match *self {
            Self::Center => serializer.serialize_str("center"),
            Self::North => serializer.serialize_str("north"),
            Self::South => serializer.serialize_str("south"),
            Self::East => serializer.serialize_str("east"),
            Self::West => serializer.serialize_str("west"),
            Self::NorthEast => serializer.serialize_str("northeast"),
            Self::NorthWest => serializer.serialize_str("northwest"),
            Self::SouthEast => serializer.serialize_str("southeast"),
            Self::SouthWest => serializer.serialize_str("southwest"),
            Self::FocalPoint { x_bps, y_bps } => {
                let x = f64::from(x_bps.min(10_000)) / 10_000.0;
                let y = f64::from(y_bps.min(10_000)) / 10_000.0;
                serializer.collect_str(&format_args!("fp:{x:.4}:{y:.4}"))
            }
        }
    }
}

impl<'de> Deserialize<'de> for Gravity {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse_strict(&s).map_err(serde::de::Error::custom)
    }
}

impl Gravity {
    /// Constructs a normalized focal point from `0.0..=1.0` coordinates.
    pub fn focal_point(x: f32, y: f32) -> Self {
        let xb = (x.clamp(0.0, 1.0) * 10_000.0).round() as u16;
        let yb = (y.clamp(0.0, 1.0) * 10_000.0).round() as u16;
        Self::FocalPoint {
            x_bps: xb,
            y_bps: yb,
        }
    }

    /// Parses a gravity name or `fp:<x>:<y>` (`0.0..=1.0`), returning `Err` on unknown strings.
    pub fn parse_strict(s: &str) -> Result<Self, String> {
        let trimmed = s.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("fp:") {
            let Some((xs, ys)) = rest.split_once(':') else {
                return Err(format!(
                    "invalid focal point '{s}' (expected fp:<0..1>:<0..1>)"
                ));
            };
            let (Ok(x), Ok(y)) = (xs.parse::<f32>(), ys.parse::<f32>()) else {
                return Err(format!("invalid focal point coordinates in '{s}'"));
            };
            if !x.is_finite()
                || !y.is_finite()
                || !(0.0..=1.0).contains(&x)
                || !(0.0..=1.0).contains(&y)
            {
                return Err(format!(
                    "focal point coordinates in '{s}' must be between 0.0 and 1.0"
                ));
            }
            return Ok(Self::focal_point(x, y));
        }
        match lower.as_str() {
            "center" | "centre" => Ok(Self::Center),
            "top" | "north" => Ok(Self::North),
            "bottom" | "south" => Ok(Self::South),
            "left" | "west" => Ok(Self::West),
            "right" | "east" => Ok(Self::East),
            "northeast" | "top-right" | "topright" => Ok(Self::NorthEast),
            "northwest" | "top-left" | "topleft" => Ok(Self::NorthWest),
            "southeast" | "bottom-right" | "bottomright" => Ok(Self::SouthEast),
            "southwest" | "bottom-left" | "bottomleft" => Ok(Self::SouthWest),
            _ => Err(format!("unknown gravity '{s}'")),
        }
    }

    pub fn from_name(s: &str) -> Self {
        Self::parse_strict(s).unwrap_or(Self::Center)
    }

    /// Computes `(left, top)` offset for an inner box `(inner_w, inner_h)` inside `(outer_w, outer_h)`.
    pub fn align_offset(
        self,
        outer_w: u32,
        outer_h: u32,
        inner_w: u32,
        inner_h: u32,
    ) -> (u32, u32) {
        let rem_w = outer_w.saturating_sub(inner_w);
        let rem_h = outer_h.saturating_sub(inner_h);
        if let Self::FocalPoint { x_bps, y_bps } = self {
            let fx = f64::from(x_bps.min(10_000)) / 10_000.0;
            let fy = f64::from(y_bps.min(10_000)) / 10_000.0;
            let ideal_x = fx * f64::from(outer_w) - f64::from(inner_w) * 0.5;
            let ideal_y = fy * f64::from(outer_h) - f64::from(inner_h) * 0.5;
            let x = (ideal_x.round() as i64).clamp(0, i64::from(rem_w)) as u32;
            let y = (ideal_y.round() as i64).clamp(0, i64::from(rem_h)) as u32;
            return (x, y);
        }
        let x = match self {
            Self::West | Self::NorthWest | Self::SouthWest => 0,
            Self::East | Self::NorthEast | Self::SouthEast => rem_w,
            Self::Center | Self::North | Self::South => rem_w / 2,
            Self::FocalPoint { .. } => unreachable!(),
        };
        let y = match self {
            Self::North | Self::NorthWest | Self::NorthEast => 0,
            Self::South | Self::SouthWest | Self::SouthEast => rem_h,
            Self::Center | Self::West | Self::East => rem_h / 2,
            Self::FocalPoint { .. } => unreachable!(),
        };
        (x, y)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Rotation {
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    pub fn from_degrees(deg: i32) -> Option<Self> {
        match deg.rem_euclid(360) {
            0 => Some(Self::Deg0),
            90 => Some(Self::Deg90),
            180 => Some(Self::Deg180),
            270 => Some(Self::Deg270),
            _ => None,
        }
    }

    pub const fn swaps_axes(self) -> bool {
        matches!(self, Self::Deg90 | Self::Deg270)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Operation {
    AutoRotate,
    Extract {
        left: u32,
        top: u32,
        width: u32,
        height: u32,
    },
    Trim {
        threshold: u8,
        color: Option<[u8; 4]>,
    },
    Extend {
        width: u32,
        height: u32,
        gravity: Gravity,
        background: [u8; 4],
    },
    Resize {
        width: Option<u32>,
        height: Option<u32>,
        scale: Option<f32>,
        fit: FitMode,
        gravity: Gravity,
        enlarge: bool,
    },
    Rotate {
        angle: Rotation,
    },
    FlipHorizontal,
    FlipVertical,
    Blur {
        sigma: f32,
    },
    Sharpen {
        sigma: f32,
    },
    Grayscale,
    WatermarkText {
        text: String,
        opacity: f32,
        gravity: Gravity,
        scale: f32,
        color: [u8; 3],
    },
    WatermarkImage {
        source: String,
        opacity: f32,
        gravity: Gravity,
        scale: f32,
        #[serde(default)]
        x_offset: i32,
        #[serde(default)]
        y_offset: i32,
        #[serde(default)]
        x_offset_pct: f32,
        #[serde(default)]
        y_offset_pct: f32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransformRequest {
    pub ops: Vec<Operation>,
    pub output_format: OutputFormat,
    pub quality: Option<u8>,
    #[serde(default)]
    pub lossless: bool,
    #[serde(default)]
    pub blurhash_components: Option<(u8, u8)>,
    #[serde(default)]
    pub background: Option<[u8; 4]>,
    #[serde(default)]
    pub png_quantize: bool,
    #[serde(default)]
    pub max_bytes: Option<usize>,
    #[serde(default)]
    pub auto_quality: Option<f32>,
    pub strip_metadata: bool,
    pub auto_orient: bool,
}

impl Default for TransformRequest {
    fn default() -> Self {
        Self {
            ops: Vec::new(),
            output_format: OutputFormat::Auto,
            quality: None,
            lossless: false,
            blurhash_components: None,
            background: None,
            png_quantize: false,
            max_bytes: None,
            auto_quality: None,
            strip_metadata: true,
            auto_orient: true,
        }
    }
}

/// Parses `#RRGGBB`, `RRGGBB`, `#RRGGBBAA`, or `RRGGBBAA` into `[r, g, b, a]`.
pub fn parse_hex_rgba(hex: &str) -> Option<[u8; 4]> {
    let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    match s.len() {
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            Some([r, g, b, 255])
        }
        8 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            let a = u8::from_str_radix(&s[6..8], 16).ok()?;
            Some([r, g, b, a])
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gravity_alignment_offsets() {
        assert_eq!(Gravity::Center.align_offset(100, 80, 40, 20), (30, 30));
        assert_eq!(Gravity::NorthWest.align_offset(100, 80, 40, 20), (0, 0));
        assert_eq!(Gravity::SouthEast.align_offset(100, 80, 40, 20), (60, 60));
        assert_eq!(Gravity::North.align_offset(100, 80, 40, 20), (30, 0));
        assert_eq!(Gravity::West.align_offset(100, 80, 40, 20), (0, 30));
        // FocalPoint (0.8, 0.2) on 100x80 with 40x20 crop: ideal=(80-20=60, 16-10=6)
        assert_eq!(
            Gravity::from_name("fp:0.8:0.2").align_offset(100, 80, 40, 20),
            (60, 6)
        );
        // Clamped to image bounds
        assert_eq!(
            Gravity::focal_point(1.0, 0.0).align_offset(100, 80, 40, 20),
            (60, 0)
        );
    }

    #[test]
    fn test_rotation_wrapping_and_validation() {
        assert_eq!(Rotation::from_degrees(0), Some(Rotation::Deg0));
        assert_eq!(Rotation::from_degrees(90), Some(Rotation::Deg90));
        assert_eq!(Rotation::from_degrees(-90), Some(Rotation::Deg270));
        assert_eq!(Rotation::from_degrees(450), Some(Rotation::Deg90));
        assert_eq!(Rotation::from_degrees(45), None);
        assert!(Rotation::Deg90.swaps_axes());
        assert!(!Rotation::Deg180.swaps_axes());
    }

    #[test]
    fn test_format_parsing_and_mime_types() {
        assert_eq!(OutputFormat::from_name("AUTO"), Some(OutputFormat::Auto));
        assert_eq!(OutputFormat::from_name("jpg"), Some(OutputFormat::Jpeg));
        assert_eq!(OutputFormat::from_name("jpeg"), Some(OutputFormat::Jpeg));
        assert_eq!(OutputFormat::from_name("png"), Some(OutputFormat::Png));
        assert_eq!(OutputFormat::from_name("webp"), Some(OutputFormat::Webp));
        assert_eq!(OutputFormat::from_name("gif"), Some(OutputFormat::Gif));
        assert_eq!(OutputFormat::from_name("tif"), Some(OutputFormat::Tiff));
        assert_eq!(OutputFormat::from_name("tiff"), Some(OutputFormat::Tiff));
        assert_eq!(
            OutputFormat::from_name("blurhash"),
            Some(OutputFormat::Blurhash)
        );
        assert_eq!(
            OutputFormat::from_name("thumbhash"),
            Some(OutputFormat::Thumbhash)
        );
        assert_eq!(OutputFormat::from_name("unknown"), None);

        assert_eq!(ResolvedFormat::Jpeg.mime_type(), "image/jpeg");
        assert_eq!(ResolvedFormat::Png.mime_type(), "image/png");
        assert_eq!(ResolvedFormat::Avif.mime_type(), "image/avif");
        assert_eq!(ResolvedFormat::Webp.mime_type(), "image/webp");
        assert_eq!(ResolvedFormat::Gif.mime_type(), "image/gif");
        assert_eq!(ResolvedFormat::Tiff.mime_type(), "image/tiff");
        assert_eq!(
            ResolvedFormat::Blurhash.mime_type(),
            "text/plain; charset=utf-8"
        );
        assert_eq!(
            ResolvedFormat::Thumbhash.mime_type(),
            "text/plain; charset=utf-8"
        );

        assert_eq!(Gravity::from_name("north"), Gravity::North);
        assert_eq!(Gravity::from_name("south"), Gravity::South);
        assert_eq!(Gravity::from_name("east"), Gravity::East);
        assert_eq!(Gravity::from_name("west"), Gravity::West);
        assert_eq!(Gravity::from_name("northeast"), Gravity::NorthEast);
        assert_eq!(Gravity::from_name("northwest"), Gravity::NorthWest);
        assert_eq!(Gravity::from_name("southeast"), Gravity::SouthEast);
        assert_eq!(Gravity::from_name("southwest"), Gravity::SouthWest);
        assert_eq!(
            Gravity::from_name("fp:0.25:0.75"),
            Gravity::focal_point(0.25, 0.75)
        );
        assert_eq!(Gravity::from_name("invalid"), Gravity::Center);
        assert_eq!(Gravity::from_name("top"), Gravity::North);
        assert_eq!(Gravity::from_name("bottom"), Gravity::South);
        assert_eq!(Gravity::from_name("left"), Gravity::West);
        assert_eq!(Gravity::from_name("right"), Gravity::East);
        assert_eq!(Gravity::from_name("top-right"), Gravity::NorthEast);
        assert_eq!(Gravity::from_name("top-left"), Gravity::NorthWest);
        assert_eq!(Gravity::from_name("bottom-right"), Gravity::SouthEast);
        assert_eq!(Gravity::from_name("bottom-left"), Gravity::SouthWest);
        assert!(Gravity::parse_strict("fp:bad").is_err());
        assert!(Gravity::parse_strict("fp:a:b").is_err());
        assert!(Gravity::parse_strict("fp:2.0:0.5").is_err());
        assert_eq!(OutputFormat::from_name("avif"), Some(OutputFormat::Avif));
    }
}
