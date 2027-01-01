use image::{Rgb32FImage, RgbImage};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// Réglages de développement. La valeur par défaut laisse l'image intacte.
///
/// Les noms des champs sont enregistrés dans le catalogue : en renommer un
/// ferait perdre sa valeur. Un champ absent prend sa valeur par défaut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DevelopSettings {
    /// En diaphragmes (EV) : +1 double la lumière.
    pub exposure: f32,
    /// De -100 à +100.
    pub contrast: f32,
    /// De -100 (noir et blanc) à +100.
    pub saturation: f32,
}

/// Passage de la lumière mesurée à l'écran, appliqué après les réglages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ToneCurve {
    /// Image déjà développée (JPEG…) : rien à faire.
    None,
    /// Données de capteur.
    Camera,
}

impl ToneCurve {
    /// Courbe en S ajustée sur les JPEG d'un Canon EOS 5D Mark IV. Elle
    /// comprime les hautes lumières au lieu de les couper à 1.
    fn apply(self, light: f32) -> f32 {
        const MIDPOINT: f32 = 0.231;
        const CONTRAST: f32 = 1.6;
        const WHITE: f32 = 1.04;
        match self {
            Self::None => light,
            Self::Camera => {
                let x = (light / MIDPOINT).powf(CONTRAST);
                WHITE * x / (1.0 + x)
            }
        }
    }
}

/// Image source en RVB linéaire (proportionnel à la lumière), jamais modifiée.
/// Pour un RAW, les hautes lumières peuvent dépasser 1.
pub struct LinearImage {
    tone: ToneCurve,
    width: usize,
    height: usize,
    pixels: Vec<[f32; 3]>,
}

impl LinearImage {
    pub fn from_srgb8(image: &RgbImage) -> Self {
        let lut: [f32; 256] = std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0));
        Self {
            tone: ToneCurve::None,
            width: image.width() as usize,
            height: image.height() as usize,
            pixels: image
                .pixels()
                .map(|p| p.0.map(|channel| lut[channel as usize]))
                .collect(),
        }
    }
}

impl LinearImage {
    pub(crate) fn from_linear(image: &Rgb32FImage, tone: ToneCurve) -> Self {
        Self {
            tone,
            width: image.width() as usize,
            height: image.height() as usize,
            pixels: image.pixels().map(|p| p.0).collect(),
        }
    }
}

/// Résultat prêt à afficher : RVB 8 bits sRGB entrelacé.
pub struct RenderedImage {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}

/// Applique les réglages. L'ordre des étapes fait partie du rendu.
pub fn render(source: &LinearImage, settings: &DevelopSettings) -> RenderedImage {
    let gain = settings.exposure.exp2();
    let saturation = 1.0 + settings.saturation / 100.0;
    let contrast = 1.0 + settings.contrast / 200.0;

    let mut rgb = vec![0; source.pixels.len() * 3];
    rgb.par_chunks_exact_mut(3)
        .zip(&source.pixels)
        .with_min_len(4096)
        .for_each(|(out, pixel)| {
            // En lumière linéaire : exposition puis saturation.
            let exposed = pixel.map(|c| c * gain);
            let luma = 0.2126 * exposed[0] + 0.7152 * exposed[1] + 0.0722 * exposed[2];
            for (out, c) in out.iter_mut().zip(exposed) {
                let saturated = (luma + (c - luma) * saturation).max(0.0);
                let toned = source.tone.apply(saturated).min(1.0);
                // En espace perceptuel : contraste autour du gris moyen.
                let value = (linear_to_srgb(toned) - 0.5) * contrast + 0.5;
                *out = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });

    RenderedImage {
        width: source.width,
        height: source.height,
        rgb,
    }
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn develop(pixel: [u8; 3], settings: DevelopSettings) -> Vec<u8> {
        let image = RgbImage::from_pixel(1, 1, image::Rgb(pixel));
        render(&LinearImage::from_srgb8(&image), &settings).rgb
    }

    #[test]
    fn default_settings_preserve_every_level() {
        for v in 0..=255 {
            let pixel = [v, 255 - v, v / 2];
            assert_eq!(develop(pixel, DevelopSettings::default()), pixel);
        }
    }

    #[test]
    fn one_stop_doubles_linear_light() {
        let settings = DevelopSettings {
            exposure: 1.0,
            ..Default::default()
        };
        let out = develop([100; 3], settings)[0];
        let ratio = srgb_to_linear(out as f32 / 255.0) / srgb_to_linear(100.0 / 255.0);
        assert!((ratio - 2.0).abs() < 0.03, "ratio = {ratio}");
    }

    #[test]
    fn minimum_saturation_gives_gray() {
        let settings = DevelopSettings {
            saturation: -100.0,
            ..Default::default()
        };
        let out = develop([200, 80, 30], settings);
        assert!(out[0] == out[1] && out[1] == out[2], "{out:?}");
    }

    #[test]
    fn lowering_exposure_recovers_raw_highlights() {
        let tones = |tone, exposure| {
            let image = Rgb32FImage::from_fn(2, 1, |x, _| image::Rgb([1.0 + x as f32; 3]));
            let settings = DevelopSettings {
                exposure,
                ..Default::default()
            };
            let rgb = render(&LinearImage::from_linear(&image, tone), &settings).rgb;
            (rgb[0], rgb[3])
        };
        let (bright, brighter) = tones(ToneCurve::Camera, -2.0);
        assert!(brighter > bright + 20, "{bright} {brighter}");
        // Sans réglage, un blanc de capteur reste blanc à l'écran.
        assert!(tones(ToneCurve::Camera, 0.0).1 >= 250);
    }

    #[test]
    fn contrast_spreads_tones() {
        let settings = DevelopSettings {
            contrast: 50.0,
            ..Default::default()
        };
        assert!(develop([60; 3], settings)[0] < 60);
        assert!(develop([200; 3], settings)[0] > 200);
    }
}
