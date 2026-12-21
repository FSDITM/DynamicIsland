//! Акцент плеера выбирается один раз при смене обложки или фона.
use di_services::Image;
use std::sync::{Arc, Weak};

#[derive(Default)]
pub struct CoverTint {
    image: Weak<Image>,
    background: u32,
    result: u32,
}

impl CoverTint {
    pub(super) fn color(&mut self, art: &Arc<Image>, background: u32) -> u32 {
        let current = Arc::downgrade(art);
        if self.background != background || !self.image.ptr_eq(&current) {
            self.result = readable(dominant(art), background);
            self.image = current;
            self.background = background;
        }
        self.result
    }
}

#[derive(Clone, Copy, Default)]
struct Swatch {
    sum: [f32; 3],
    weight: f32,
}

// Сэмплируем квадрат, видимый в плеере. Отбрасываем прозрачные поля
// и почти серые участки, чтобы один яркий пиксель не перекрасил интерфейс.
fn dominant(image: &Image) -> [u8; 3] {
    let w = image.width as usize;
    let h = image.height as usize;
    let side = w.min(h);
    let samples = side.min(28);
    let mut groups = [Swatch::default(); 12];
    let mut count = 0;
    let center = |i| (2 * i + 1) * side / (2 * samples);
    for row in 0..samples {
        let y = (h - side) / 2 + center(row);
        for col in 0..samples {
            let x = (w - side) / 2 + center(col);
            let offset = (y * w + x) * 4;
            let Some(&[b, g, r, a]) = image.bgra.get(offset..offset + 4) else {
                continue;
            };
            if a < 210 {
                continue;
            }
            let (high, low) = (r.max(g).max(b), r.min(g).min(b));
            let chroma = high - low;
            if high < 45 || chroma < 24 {
                continue;
            }
            let [rr, gg, bb] = [r, g, b].map(f32::from);
            let range = chroma as f32;
            let hue = if high == r {
                (gg - bb) / range
            } else if high == g {
                2. + (bb - rr) / range
            } else {
                4. + (rr - gg) / range
            };
            let group = &mut groups[(hue * 2.).round().rem_euclid(12.) as usize];
            let weight = 0.3 + range / 255.;
            for (sum, component) in group.sum.iter_mut().zip([rr, gg, bb]) {
                *sum += weight * component * 255. / a as f32;
            }
            group.weight += weight;
            count += 1;
        }
    }
    if count == 0 || count * 100 < samples * samples {
        return [145, 153, 165];
    }
    let best = groups
        .iter()
        .max_by(|a, b| a.weight.total_cmp(&b.weight))
        .unwrap();
    best.sum.map(|c| (c / best.weight).round() as u8)
}

fn luminance(rgb: [u8; 3]) -> f32 {
    let [r, g, b] = rgb.map(|channel| {
        let v = channel as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

// Подмешиваем белый или чёрный в исходный цвет без сдвига оттенка.
// Небольшой запас компенсирует свет от обложки у полосы воспроизведения.
fn readable(base: [u8; 3], background: u32) -> u32 {
    let [_, r, g, b] = background.to_be_bytes();
    let bg = luminance([r, g, b]);
    let end = if bg < 0.179 { 255. } else { 0. };
    for step in 0..=32 {
        let t = step as f32 / 32.;
        let rgb = base.map(|c| (c as f32 * (1. - t) + end * t).round() as u8);
        if contrast(luminance(rgb), bg) >= 5.2 || step == 32 {
            return u32::from_be_bytes([255, rgb[0], rgb[1], rgb[2]]);
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_color_is_readable_on_light_and_dark_backgrounds() {
        for bg in [0xffedf1f7_u32, 0xff0a0a0c, 0xff22273c, 0xff757575] {
            let [_, red, green, blue] = bg.to_be_bytes();
            for base in [
                [255, 255, 0],
                [20, 42, 155],
                [16, 95, 10],
                [0, 0, 0],
                [255, 255, 255],
            ] {
                let [_, r, g, b] = readable(base, bg).to_be_bytes();
                assert!(contrast(luminance([r, g, b]), luminance([red, green, blue])) >= 4.5);
            }
        }
    }

    #[test]
    fn actual_cover_beats_a_single_hot_pixel_and_transparent_border() {
        let mut pixels = [76, 182, 38, 255].repeat(20 * 20);
        pixels[0..4].copy_from_slice(&[0, 0, 255, 255]);
        for px in pixels[4..800].chunks_exact_mut(4) {
            px.copy_from_slice(&[0, 0, 150, 150]);
        }
        let cover = Arc::new(Image {
            width: 20,
            height: 20,
            bgra: pixels,
        });
        assert_eq!(dominant(&cover), [38, 182, 76]);
        let mut cache = CoverTint::default();
        let dark = cache.color(&cover, 0xff0a0a0c);
        assert_eq!(dark, cache.color(&cover, 0xff0a0a0c));
        assert_ne!(dark, cache.color(&cover, 0xffedf1f7));
        drop(cover);
        assert!(cache.image.upgrade().is_none());
    }
}
