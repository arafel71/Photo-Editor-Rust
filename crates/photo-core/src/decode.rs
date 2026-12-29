use std::{
    fmt,
    fs::File,
    io::{BufReader, Cursor},
    path::Path,
};

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

use crate::{LinearImage, PhotoFormat, cr2};

#[derive(Debug)]
pub enum DecodeError {
    UnsupportedFormat,
    RawNotSupportedYet,
    /// Fichier brut abîmé ou de structure inattendue.
    InvalidRaw(&'static str),
    Io(std::io::Error),
    Image(image::ImageError),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat => write!(f, "format non pris en charge"),
            Self::RawNotSupportedYet => write!(f, "ce format RAW n'est pas encore pris en charge"),
            Self::InvalidRaw(reason) => write!(f, "fichier RAW illisible : {reason}"),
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

/// Charge une photo, redressée selon son orientation et réduite pour que son
/// plus grand côté ne dépasse pas `max_side` pixels.
///
/// Pour un CR2, il s'agit de l'aperçu déjà développé par l'appareil et non
/// des données du capteur.
pub fn load_preview(path: &Path, max_side: u32) -> Result<LinearImage, DecodeError> {
    let (mut image, orientation) = match PhotoFormat::from_path(path) {
        Some(PhotoFormat::Standard) => {
            let mut decoder = ImageReader::open(path)?
                .with_guessed_format()?
                .into_decoder()?;
            let orientation = decoder.orientation()?;
            (DynamicImage::from_decoder(decoder)?, orientation)
        }
        Some(PhotoFormat::Cr2) => {
            let preview = cr2::read_preview(&mut BufReader::new(File::open(path)?))?;
            let jpeg = Cursor::new(preview.jpeg);
            let image = ImageReader::with_format(jpeg, ImageFormat::Jpeg).decode()?;
            (image, preview.orientation)
        }
        Some(PhotoFormat::Raw) => return Err(DecodeError::RawNotSupportedYet),
        None => return Err(DecodeError::UnsupportedFormat),
    };
    if image.width().max(image.height()) > max_side {
        image = image.thumbnail(max_side, max_side);
    }
    image.apply_orientation(orientation);

    // Simplification : profils ICC ignorés (sRGB supposé), 8 bits par canal.
    Ok(LinearImage::from_srgb8(&image.into_rgb8()))
}
