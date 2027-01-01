//! Moteur image. Ne dépend ni de l'interface ni du catalogue.

mod cr2;
mod decode;
mod develop;
mod downscale;
mod format;
mod raw;
mod thumbnail;

pub use decode::{DecodeError, LoadedPhoto, load_preview};
pub use develop::{DevelopSettings, LinearImage, RenderedImage, render};
pub use format::PhotoFormat;
pub use thumbnail::{create_thumbnail, decode_thumbnail};
