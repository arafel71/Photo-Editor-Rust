use std::{
    fmt,
    fs::File,
    io::{BufReader, Cursor},
    path::Path,
};

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, metadata::Orientation};

use crate::{LinearImage, PhotoFormat, cr2, raw};

#[derive(Debug)]
pub enum DecodeError {
    UnsupportedFormat,
    /// Capteur autre que Bayer (X-Trans, sRAW, monochrome…).
    UnsupportedSensor,
    /// Erreur du décodeur RAW.
    Raw(String),
    /// CR2 abîmé ou de structure inattendue.
    InvalidRaw(&'static str),
    Io(std::io::Error),
    Image(image::ImageError),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat => write!(f, "format non pris en charge"),
            Self::UnsupportedSensor => write!(f, "type de capteur non pris en charge"),
            Self::Raw(e) => write!(f, "décodage RAW impossible : {e}"),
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

/// Photo prête à être développée.
pub struct LoadedPhoto {
    pub image: LinearImage,
    /// Renseigné si l'image vient d'une solution de secours, moins bonne.
    pub warning: Option<String>,
}

/// Charge une photo, redressée selon son orientation et réduite pour que son
/// plus grand côté ne dépasse pas `max_side` pixels.
pub fn load_preview(path: &Path, max_side: u32) -> Result<LoadedPhoto, DecodeError> {
    let mut warning = None;
    let image = match PhotoFormat::from_path(path) {
        Some(PhotoFormat::Standard) => load_standard(path, max_side)?,
        Some(PhotoFormat::Raw) => raw::develop(path, max_side)?,
        Some(PhotoFormat::Cr2) => match raw::develop(path, max_side) {
            Ok(image) => image,
            Err(raw_error) => {
                // Si l'aperçu manque aussi, c'est l'erreur RAW qui renseigne.
                let Ok(image) = load_cr2_embedded(path, max_side) else {
                    return Err(raw_error);
                };
                warning = Some(format!("Aperçu JPEG de l'appareil ({raw_error})"));
                image
            }
        },
        None => return Err(DecodeError::UnsupportedFormat),
    };
    Ok(LoadedPhoto { image, warning })
}

fn load_standard(path: &Path, max_side: u32) -> Result<LinearImage, DecodeError> {
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let image = DynamicImage::from_decoder(decoder)?;
    Ok(prepare_srgb(image, orientation, max_side))
}

fn load_cr2_embedded(path: &Path, max_side: u32) -> Result<LinearImage, DecodeError> {
    let preview = cr2::read_preview(&mut BufReader::new(File::open(path)?))?;
    let image = ImageReader::with_format(Cursor::new(preview.jpeg), ImageFormat::Jpeg).decode()?;
    Ok(prepare_srgb(image, preview.orientation, max_side))
}

/// Simplification : profils ICC ignorés (sRGB supposé), 8 bits par canal.
fn prepare_srgb(mut image: DynamicImage, orientation: Orientation, max_side: u32) -> LinearImage {
    if image.width().max(image.height()) > max_side {
        image = image.thumbnail(max_side, max_side);
    }
    image.apply_orientation(orientation);
    LinearImage::from_srgb8(&image.into_rgb8())
}
