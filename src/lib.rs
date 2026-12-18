//! Photo Culling Assistant: burst grouping, technical quality flags and cull decisions for a
//! folder of photos, with darktable sidecar export.
//!
//! Everything outside [`ui`] is independent of egui and covered by unit tests.

pub mod analysis;
pub mod bursts;
pub mod darktable;
pub mod decode;
pub mod fsutil;
pub mod library;
pub mod quality;
pub mod scan;
pub mod settings;
pub mod sidecar;
pub mod similar;
pub mod ui;
