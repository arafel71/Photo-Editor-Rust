//! Vignettes : petites images JPEG, calculées une fois puis conservées.

use std::{
    fs::File,
    io::{BufReader, Cursor},
    path::Path,
};

use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbImage, codecs::jpeg::JpegEncoder,
    metadata::Orientation,
};
use jpeg_decoder::PixelFormat;

use crate::{DecodeError, DevelopSettings, PhotoFormat, RenderedImage, cr2, raw, render};

const MAX_SIDE: u32 = 320;
const QUALITY: u8 = 85;

/// Crée la vignette d'une photo, au format JPEG. Elle montre la photo telle
/// que l'appareil l'a rendue, sans les réglages de développement.
pub fn create_thumbnail(path: &Path) -> Result<Vec<u8>, DecodeError> {
    let image = match PhotoFormat::from_path(path) {
        Some(PhotoFormat::Standard) => from_standard(path)?,
        // Le JPEG de l'appareil est bien plus rapide à lire que le RAW.
        Some(PhotoFormat::Cr2) => from_cr2(path).or_else(|_| from_raw(path))?,
        Some(PhotoFormat::Raw) => from_raw(path)?,
        None => return Err(DecodeError::UnsupportedFormat),
    };
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, QUALITY).encode_image(&image)?;
    Ok(jpeg)
}

/// Décode une vignette produite par `create_thumbnail`.
pub fn decode_thumbnail(jpeg: &[u8]) -> Result<RenderedImage, DecodeError> {
    let image = ImageReader::with_format(Cursor::new(jpeg), ImageFormat::Jpeg)
        .decode()?
        .into_rgb8();
    Ok(RenderedImage {
        width: image.width() as usize,
        height: image.height() as usize,
        rgb: image.into_raw(),
    })
}

fn from_standard(path: &Path) -> Result<RgbImage, DecodeError> {
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let is_jpeg = reader.format() == Some(ImageFormat::Jpeg);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let image = if is_jpeg {
        drop(decoder);
        decode_jpeg_reduced(&std::fs::read(path)?)?
    } else {
        DynamicImage::from_decoder(decoder)?
    };
    Ok(finish(image, orientation))
}

fn from_cr2(path: &Path) -> Result<RgbImage, DecodeError> {
    let preview = cr2::read_preview(&mut BufReader::new(File::open(path)?))?;
    Ok(finish(
        decode_jpeg_reduced(&preview.jpeg)?,
        preview.orientation,
    ))
}

fn from_raw(path: &Path) -> Result<RgbImage, DecodeError> {
    let image = render(&raw::develop(path, MAX_SIDE)?, &DevelopSettings::default());
    Ok(
        RgbImage::from_raw(image.width as u32, image.height as u32, image.rgb)
            .expect("le tampon a la taille annoncée"),
    )
}

fn finish(mut image: DynamicImage, orientation: Orientation) -> RgbImage {
    if image.width().max(image.height()) > MAX_SIDE {
        image = image.thumbnail(MAX_SIDE, MAX_SIDE);
    }
    image.apply_orientation(orientation);
    image.into_rgb8()
}

/// Décode un JPEG directement à 1/2, 1/4 ou 1/8 de sa taille, sans calculer
/// les pixels inutiles. Le résultat reste au moins aussi grand que la vignette.
fn decode_jpeg_reduced(jpeg: &[u8]) -> Result<DynamicImage, DecodeError> {
    let mut decoder = jpeg_decoder::Decoder::new(jpeg);
    let side = MAX_SIDE as u16;
    let reduced = decoder
        .scale(side, side)
        .and_then(|(width, height)| {
            let pixels = decoder.decode()?;
            Ok((u32::from(width), u32::from(height), pixels))
        })
        .ok()
        .and_then(
            |(width, height, pixels)| match decoder.info()?.pixel_format {
                PixelFormat::RGB24 => RgbImage::from_raw(width, height, pixels).map(Into::into),
                PixelFormat::L8 => {
                    image::GrayImage::from_raw(width, height, pixels).map(Into::into)
                }
                _ => None,
            },
        );
    match reduced {
        Some(image) => Ok(image),
        // Variantes rares (CMJN…) : décodage complet habituel.
        None => Ok(ImageReader::with_format(Cursor::new(jpeg), ImageFormat::Jpeg).decode()?),
    }
}

#[cfg(test)]
mod tests {
    use image::Rgb;

    use super::*;

    fn thumbnail_of(image: DynamicImage, extension: &str) -> RenderedImage {
        let name = format!("photo-thumbnail-{}.{extension}", std::process::id());
        let path = std::env::temp_dir().join(name);
        image.save(&path).unwrap();
        let jpeg = create_thumbnail(&path);
        std::fs::remove_file(&path).unwrap();
        decode_thumbnail(&jpeg.unwrap()).unwrap()
    }

    #[test]
    fn keeps_proportions_and_color() {
        let color = [200, 120, 40];
        for extension in ["jpg", "png"] {
            let source = RgbImage::from_pixel(3000, 2000, Rgb(color));
            let image = thumbnail_of(source.into(), extension);
            assert_eq!((image.width, image.height), (320, 213), "{extension}");
            for (actual, expected) in image.rgb[..3].iter().zip(color) {
                assert!(actual.abs_diff(expected) <= 4, "{:?}", &image.rgb[..3]);
            }
        }
    }

    #[test]
    fn grayscale_and_small_images_work() {
        let image = thumbnail_of(image::GrayImage::new(50, 80).into(), "jpeg");
        assert_eq!((image.width, image.height), (50, 80));
    }

    #[test]
    fn damaged_file_is_an_error() {
        assert!(decode_thumbnail(b"pas un jpeg").is_err());
    }
}
