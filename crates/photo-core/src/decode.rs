use std::{fmt, path::Path};

use image::{DynamicImage, ImageDecoder, ImageReader};

use crate::{LinearImage, PhotoFormat};

#[derive(Debug)]
pub enum DecodeError {
    UnsupportedFormat,
    /// Point d'extension : c'est ici que se branchera le décodeur RAW.
    RawNotSupportedYet,
    Io(std::io::Error),
    Image(image::ImageError),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat => write!(f, "format non pris en charge"),
            Self::RawNotSupportedYet => write!(f, "le décodage RAW n'est pas encore implémenté"),
            Self::Io(e) => write!(f, "lecture impossible : {e}"),
            Self::Image(e) => write!(f, "décodage impossible : {e}"),
        }
    }
}

impl std::error::Error for DecodeError {}

impl From<std::io::Error> for DecodeError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<image::ImageError> for DecodeError {
    fn from(e: image::ImageError) -> Self {
        Self::Image(e)
    }
}

/// Charge une photo, redressée selon son orientation EXIF et réduite pour que
/// son plus grand côté ne dépasse pas `max_side` pixels.
pub fn load_preview(path: &Path, max_side: u32) -> Result<LinearImage, DecodeError> {
    match PhotoFormat::from_path(path) {
        Some(PhotoFormat::Standard) => {}
        Some(PhotoFormat::Raw) => return Err(DecodeError::RawNotSupportedYet),
        None => return Err(DecodeError::UnsupportedFormat),
    }

    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    if image.width().max(image.height()) > max_side {
        image = image.thumbnail(max_side, max_side);
    }
    image.apply_orientation(orientation);

    // Simplification : profils ICC ignorés (sRGB supposé), 8 bits par canal.
    Ok(LinearImage::from_srgb8(&image.into_rgb8()))
}
