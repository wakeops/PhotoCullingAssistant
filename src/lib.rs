//! Photo Culling Assistant: burst grouping, technical quality flags and cull decisions for a
//! folder of photos, with darktable sidecar export.

pub mod analysis;
pub mod app;
pub mod bursts;
pub mod darktable;
pub mod decode;
pub mod icons;
pub mod layout;
pub mod library;
pub mod scan;
pub mod settings;
pub mod settings_ui;
pub mod sidecar;
pub mod similar;
