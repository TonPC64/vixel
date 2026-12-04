//! High-velocity, minimal-memory Pure-Rust image processor, signed HTTP proxy, and CLI.
//!
//! `vixel` can be used as:
//! - **A Rust library** via [`engine::ImageEngine`] and the lower-level [`engine`] modules
//! - **A local CLI** (`vixel img info`, `vixel img process`)
//! - **An HTTP image server & signed proxy** (`vixel-server`)
//!
//! Links: [crates.io](https://crates.io/crates/vixel) · [GitHub](https://github.com/TonPC64/vixel) · [Docs](https://tonpc64.github.io/vixel/)
//!
//! # Quick Start (Rust Library)
//!
//! ```no_run
//! use vixel::config::AppConfig;
//! use vixel::engine::ImageEngine;
//! use vixel::engine::ops::{FitMode, Gravity, Operation, OutputFormat, TransformRequest};
//!
//! # fn main() -> Result<(), vixel::error::AppError> {
//! let engine = ImageEngine::new(&AppConfig::default());
//! let input = std::fs::read("photo.jpg").expect("read input image");
//!
//! let req = TransformRequest {
//!     ops: vec![Operation::Resize {
//!         width: Some(800),
//!         height: Some(600),
//!         scale: None,
//!         fit: FitMode::Cover,
//!         gravity: Gravity::Center,
//!         enlarge: false,
//!     }],
//!     output_format: OutputFormat::Webp,
//!     quality: Some(82),
//!     ..Default::default()
//! };
//!
//! let output = engine.execute_sync(&input, &req, None)?;
//! std::fs::write("thumbnail.webp", &output.bytes).expect("write output image");
//! # Ok(())
//! # }
//! ```
//!
//! # Modules
//!
//! - [`engine`] — Core image decoding, planning, SIMD resizing, filters, smart-crop, watermarking, and encoding.
//! - [`error`] — Unified [`error::AppError`] type.
//! - [`server`], [`source`], [`cache`], [`config`], [`cgroup`], [`telemetry`] — HTTP proxy/REST server, storage backends, caching, and observability (non-`wasm32` targets).

#[cfg(not(target_arch = "wasm32"))]
pub mod bench_cli;
#[cfg(not(target_arch = "wasm32"))]
pub mod cache;
#[cfg(not(target_arch = "wasm32"))]
pub mod cgroup;
#[cfg(not(target_arch = "wasm32"))]
pub mod config;
pub mod engine;
pub mod error;
#[cfg(not(target_arch = "wasm32"))]
pub mod server;
#[cfg(not(target_arch = "wasm32"))]
pub mod source;
#[cfg(not(target_arch = "wasm32"))]
pub mod telemetry;
#[cfg(target_arch = "wasm32")]
mod wasm;
