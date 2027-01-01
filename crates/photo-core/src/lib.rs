//! Moteur image. Ne dépend ni de l'interface ni du catalogue.

mod cr2;
mod decode;
mod develop;
mod downscale;
mod format;
mod raw;

pub use decode::{DecodeError, LoadedPhoto, load_preview};
pub use develop::{DevelopSettings, LinearImage, RenderedImage, render};
pub use format::PhotoFormat;
