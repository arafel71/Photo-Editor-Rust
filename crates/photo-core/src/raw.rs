//! Développement des données brutes du capteur vers du RVB linéaire.
//!
//! `rawler` décompresse le fichier et fournit les caractéristiques de
//! l'appareil. Le développement est fait ici, sans écrêter les hautes
//! lumières : elles restent récupérables en baissant l'exposition.

use std::path::Path;

use image::{DynamicImage, Rgb32FImage, metadata::Orientation};
use rawler::{
    RawImage, RawImageData,
    decoders::RawDecodeParams,
    imgop::{Point, Rect, sensor::SensorType, xyz::Illuminant},
    rawimage::RawPhotometricInterpretation,
    rawsource::RawSource,
};
use rayon::prelude::*;

use crate::{DecodeError, LinearImage, develop::ToneCurve, downscale::downscale};

type Matrix = [[f32; 3]; 3];

const SRGB_TO_XYZ: Matrix = [
    [0.412_456, 0.357_576, 0.180_437],
    [0.212_673, 0.715_152, 0.072_175],
    [0.019_334, 0.119_192, 0.950_304],
];

/// Seuil, en fraction de la saturation du capteur, à partir duquel la couleur
/// n'est plus fiable.
const HIGHLIGHT_START: f32 = 0.8;

pub fn develop(path: &Path, max_side: u32) -> Result<LinearImage, DecodeError> {
    let source = RawSource::new(path)?;
    let params = RawDecodeParams::default();
    let raw = rawler::decode(&source, &params).map_err(raw_error)?;
    let metadata = rawler::get_decoder(&source)
        .and_then(|decoder| decoder.raw_metadata(&source, &params))
        .map_err(raw_error)?;

    let (width, height, pixels) = develop_half_size(&raw)?;
    let image = Rgb32FImage::from_raw(width as u32, height as u32, pixels)
        .expect("le tampon a la taille annoncée");
    let mut image = DynamicImage::ImageRgb32F(downscale(image, max_side));
    let orientation = metadata
        .exif
        .orientation
        .and_then(|value| Orientation::from_exif(value as u8))
        .unwrap_or(Orientation::NoTransforms);
    image.apply_orientation(orientation);
    Ok(LinearImage::from_linear(
        &image.into_rgb32f(),
        ToneCurve::Camera,
    ))
}

fn raw_error(e: rawler::RawlerError) -> DecodeError {
    DecodeError::Raw(e.to_string())
}

/// Chaque bloc de 2×2 photosites (R, V, V, B) donne un pixel. L'image fait
/// donc la moitié de la définition du capteur, sans couleur interpolée. C'est
/// assez pour un aperçu ; un zoom à 100 % demandera un vrai dématriçage.
fn develop_half_size(raw: &RawImage) -> Result<(usize, usize, Vec<f32>), DecodeError> {
    let RawPhotometricInterpretation::Cfa(config) = &raw.photometric else {
        return Err(DecodeError::UnsupportedSensor);
    };
    if raw.cpp != 1
        || config.sensor != SensorType::Bayer
        || !config.cfa.is_rgb()
        || raw.fuji_rotation_width.is_some()
    {
        return Err(DecodeError::UnsupportedSensor);
    }

    let area = raw
        .crop_area
        .or(raw.active_area)
        .unwrap_or(Rect::new(Point::new(0, 0), raw.dim()));
    let black = raw.blacklevel.as_bayer_array();
    let white = raw.whitelevel.as_bayer_array();
    // Pour chaque photosite du bloc : couleur (0 = R, 1 = V, 2 = B) et niveaux.
    let sites: [Site; 4] = std::array::from_fn(|i| {
        let (dy, dx) = (i / 2, i % 2);
        let (y, x) = (area.p.y + dy, area.p.x + dx);
        let level = (y % 2) * 2 + x % 2;
        Site {
            offset: dy * raw.width + dx,
            color: config.cfa.color_at(y, x),
            black: black[level],
            scale: 1.0 / (white[level] - black[level]),
        }
    });
    let saturation = (sensor_saturation(raw) - black[0]) / (white[0] - black[0]);
    let color = ColorTransform::new(raw, saturation)?;
    let (width, height) = (area.d.w / 2, area.d.h / 2);
    let origin = area.p.y * raw.width + area.p.x;
    let mut out = vec![0.0; width * height * 3];
    let mut develop_rows = |sample: &(dyn Fn(usize) -> f32 + Sync)| {
        out.par_chunks_exact_mut(width * 3)
            .enumerate()
            .for_each(|(row, line)| {
                let start = origin + row * 2 * raw.width;
                for (column, pixel) in line.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let mut sensor = [0.0; 3];
                    for site in &sites {
                        let value = sample(start + column * 2 + site.offset);
                        let value = (value - site.black) * site.scale;
                        // Deux photosites verts par bloc : on fait la moyenne.
                        let weight = if site.color == 1 { 0.5 } else { 1.0 };
                        sensor[site.color] += value * weight;
                    }
                    *pixel = color.apply(sensor);
                }
            });
    };
    match &raw.data {
        RawImageData::Integer(data) => develop_rows(&|i| data[i].into()),
        RawImageData::Float(data) => develop_rows(&|i| data[i]),
    }
    Ok((width, height, out))
}

/// Valeur brute de saturation. Le blanc nominal inscrit par Canon est nettement
/// plus bas (jusqu'à 0,4 EV) : s'y fier ferait perdre du détail récupérable.
fn sensor_saturation(raw: &RawImage) -> f32 {
    let nominal = raw.whitelevel.as_bayer_array()[0];
    match &raw.data {
        RawImageData::Integer(data) => nominal.max(brightest_level(data).into()),
        RawImageData::Float(_) => nominal,
    }
}

/// Plus haute valeur atteinte, sans compter une infime part de pixels chauds.
fn brightest_level(data: &[u16]) -> u16 {
    let mut histogram = vec![0_usize; usize::from(u16::MAX) + 1];
    for value in data {
        histogram[usize::from(*value)] += 1;
    }
    let ignored = data.len() / 100_000;
    let mut above = 0;
    for level in (0..=u16::MAX).rev() {
        above += histogram[usize::from(level)];
        if above > ignored {
            return level;
        }
    }
    0
}

struct Site {
    offset: usize,
    color: usize,
    black: f32,
    scale: f32,
}

/// Balance des blancs de la prise de vue, puis couleurs du capteur vers sRGB.
struct ColorTransform {
    white_balance: [f32; 3],
    camera_to_srgb: Matrix,
    /// Valeur au-delà de laquelle le capteur ne mesure plus rien.
    saturation: f32,
}

impl ColorTransform {
    fn new(raw: &RawImage, saturation: f32) -> Result<Self, DecodeError> {
        let [r, g, b, _] = raw.wb_coeffs;
        let white_balance = if [r, g, b].iter().all(|c| c.is_finite() && *c > 0.0) {
            [r / g, 1.0, b / g]
        } else {
            [1.0; 3]
        };
        let (_, xyz_to_camera) = raw
            .color_matrix_find_first([
                Illuminant::D65,
                Illuminant::Daylight,
                Illuminant::D55,
                Illuminant::D50,
                Illuminant::A,
            ])
            .filter(|(_, matrix)| matrix.len() == 9)
            .ok_or(DecodeError::UnsupportedSensor)?;
        let xyz_to_camera: Matrix =
            std::array::from_fn(|i| std::array::from_fn(|j| xyz_to_camera[i * 3 + j]));
        let camera_to_srgb =
            camera_to_srgb(&xyz_to_camera).ok_or(DecodeError::UnsupportedSensor)?;
        Ok(Self {
            white_balance,
            camera_to_srgb,
            saturation,
        })
    }

    /// `sensor` : 0 = noir, 1 = blanc nominal. Le résultat peut dépasser 1.
    fn apply(&self, sensor: [f32; 3]) -> [f32; 3] {
        let peak = sensor[0].max(sensor[1]).max(sensor[2]) / self.saturation;
        let balanced: [f32; 3] = std::array::from_fn(|i| sensor[i] * self.white_balance[i]);
        let rgb = self
            .camera_to_srgb
            .map(|row| row[0] * balanced[0] + row[1] * balanced[1] + row[2] * balanced[2]);

        // Un canal saturé fausse la teinte (ciels magenta) : on glisse vers un
        // blanc neutre d'intensité moyenne, sans marche visible.
        let t = ((peak - HIGHLIGHT_START) / (1.0 - HIGHLIGHT_START)).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        let neutral = balanced.iter().sum::<f32>() / 3.0;
        rgb.map(|c| (c + (neutral - c) * t).max(0.0))
    }
}

/// Inverse la matrice de l'appareil, normalisée pour qu'un gris reste gris.
fn camera_to_srgb(xyz_to_camera: &Matrix) -> Option<Matrix> {
    let srgb_to_camera: Matrix = std::array::from_fn(|i| {
        let row: [f32; 3] = std::array::from_fn(|j| {
            (0..3)
                .map(|k| xyz_to_camera[i][k] * SRGB_TO_XYZ[k][j])
                .sum()
        });
        let sum: f32 = row.iter().sum();
        row.map(|v| v / sum)
    });
    invert(&srgb_to_camera)
}

fn invert(m: &Matrix) -> Option<Matrix> {
    let cofactor = |r: usize, c: usize| {
        let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let determinant: f32 = (0..3).map(|c| m[0][c] * cofactor(0, c)).sum();
    if !determinant.is_normal() {
        return None;
    }
    Some(std::array::from_fn(|i| {
        std::array::from_fn(|j| cofactor(j, i) / determinant)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Matrice D65 du Canon EOS 5D Mark IV.
    const CAMERA: Matrix = [
        [0.6446, -0.0366, -0.0864],
        [-0.4436, 1.2204, 0.2513],
        [-0.0952, 0.2496, 0.6348],
    ];

    fn transform() -> ColorTransform {
        ColorTransform {
            white_balance: [2.0, 1.0, 1.5],
            camera_to_srgb: camera_to_srgb(&CAMERA).unwrap(),
            saturation: 1.25,
        }
    }

    fn assert_neutral(rgb: [f32; 3], expected: f32) {
        assert!(rgb.iter().all(|c| (c - expected).abs() < 1e-3), "{rgb:?}");
    }

    #[test]
    fn neutral_subject_stays_neutral() {
        assert_neutral(transform().apply([0.1, 0.2, 0.2 / 1.5]), 0.2);
    }

    #[test]
    fn saturated_sensor_gives_white_above_one() {
        assert_neutral(transform().apply([1.25; 3]), 1.875);
    }

    #[test]
    fn color_is_kept_between_nominal_white_and_saturation() {
        let [r, _, b] = transform().apply([0.3, 1.1, 1.0]);
        assert!(b > r + 0.5, "{r} {b}");
    }

    #[test]
    fn brightest_level_ignores_hot_pixels() {
        let mut data = vec![500; 200_000];
        data[..1000].fill(13_422);
        data[5000] = 16_000;
        assert_eq!(brightest_level(&data), 13_422);
    }

    #[test]
    fn singular_matrix_is_rejected() {
        assert!(invert(&[[1.0; 3]; 3]).is_none());
    }
}
