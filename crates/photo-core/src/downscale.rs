//! Réduction d'images en virgule flottante.
//!
//! La crate `image` ne convient pas ici : `thumbnail` ajoute un arrondi prévu
//! pour les entiers et `resize` écrête à 1, donc perd les hautes lumières.

use image::Rgb32FImage;
use rayon::prelude::*;

/// Réduit l'image par moyenne de surface pour que son plus grand côté ne
/// dépasse pas `max_side`. Une image déjà assez petite est rendue telle quelle.
pub fn downscale(source: Rgb32FImage, max_side: u32) -> Rgb32FImage {
    let (width, height) = source.dimensions();
    let longest = width.max(height);
    if longest <= max_side {
        return source;
    }
    let scaled = |side: u32| {
        let side = u64::from(side) * u64::from(max_side);
        ((side + u64::from(longest) / 2) / u64::from(longest)).max(1) as u32
    };
    let (new_width, new_height) = (scaled(width), scaled(height));
    let columns = spans(width, new_width);
    let rows = spans(height, new_height);

    let samples = source.as_raw();
    let stride = width as usize * 3;
    let mut out = vec![0.0; new_width as usize * new_height as usize * 3];
    out.par_chunks_exact_mut(new_width as usize * 3)
        .zip(&rows)
        .for_each(|(line, row)| {
            // D'abord verticalement, puis horizontalement.
            let mut merged = vec![0.0; stride];
            for (i, weight) in row.weights.iter().enumerate() {
                let start = (row.start + i) * stride;
                for (sum, value) in merged.iter_mut().zip(&samples[start..start + stride]) {
                    *sum += value * weight;
                }
            }
            for (pixel, column) in line.as_chunks_mut::<3>().0.iter_mut().zip(&columns) {
                let covered = merged.as_chunks::<3>().0[column.start..].iter();
                for (weight, value) in column.weights.iter().zip(covered) {
                    for channel in 0..3 {
                        pixel[channel] += value[channel] * weight;
                    }
                }
            }
        });
    Rgb32FImage::from_raw(new_width, new_height, out).expect("le tampon a la taille annoncée")
}

/// Pixels sources couverts par un pixel réduit ; la somme des poids vaut 1.
struct Span {
    start: usize,
    weights: Vec<f32>,
}

fn spans(from: u32, to: u32) -> Vec<Span> {
    let ratio = f64::from(from) / f64::from(to);
    (0..to)
        .map(|i| {
            let begin = f64::from(i) * ratio;
            let end = (begin + ratio).min(f64::from(from));
            let start = begin as usize;
            let weights = (start..end.ceil() as usize)
                .map(|p| {
                    let overlap = end.min(p as f64 + 1.0) - begin.max(p as f64);
                    (overlap / (end - begin)) as f32
                })
                .collect();
            Span { start, weights }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use image::Rgb;

    use super::*;

    #[test]
    fn keeps_flat_values_even_above_one() {
        for value in [0.0, 0.01, 2.5] {
            let source = Rgb32FImage::from_pixel(331, 220, Rgb([value; 3]));
            let out = downscale(source, 160);
            assert_eq!(out.dimensions(), (160, 106));
            assert!(out.iter().all(|v| (v - value).abs() < 1e-4));
        }
    }

    #[test]
    fn preserves_total_light() {
        let source = Rgb32FImage::from_fn(97, 61, |x, y| Rgb([(x * y) as f32, x as f32, y as f32]));
        let mean = |image: &Rgb32FImage| image.iter().sum::<f32>() / image.len() as f32;
        let expected = mean(&source);
        let actual = mean(&downscale(source, 40));
        assert!((actual / expected - 1.0).abs() < 1e-3);
    }

    #[test]
    fn small_image_is_untouched() {
        let source = Rgb32FImage::from_fn(5, 4, |x, y| Rgb([x as f32, y as f32, 0.0]));
        assert_eq!(downscale(source.clone(), 5), source);
    }
}
