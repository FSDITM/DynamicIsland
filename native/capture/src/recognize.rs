use crate::frame::Frame;
use windows::{
    core::{Result, HSTRING},
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
};

fn qr_bytes(bytes: &[u8], w: usize, h: usize) -> Option<String> {
    if w < 21 || h < 21 {
        return None;
    }
    let mut image = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
        let p = &bytes[4 * (y * w + x)..];
        ((u16::from(p[0]) * 29 + u16::from(p[1]) * 150 + u16::from(p[2]) * 77) >> 8) as u8
    });
    let grids = image.detect_grids();
    grids
        .iter()
        .find_map(|g| g.decode().ok().map(|(_, text)| text))
}
pub fn qr(img: &Frame) -> Option<String> {
    qr_bytes(img.bytes(), img.w as usize, img.h as usize)
}

struct Line {
    text: String,
    x: f32,
    right: f32,
    y: f32,
    h: f32,
    ru: bool,
}
impl Line {
    fn score(&self) -> f32 {
        let mut clean = 0;
        let mut native = 0;
        let mut total = 0;
        for word in self.text.split_whitespace() {
            let mut classes = 0;
            let mut len = 0;
            for c in word.trim_matches(|c: char| !c.is_alphanumeric()).chars() {
                let class = match c {
                    'А'..='я' | 'Ё' | 'ё' => 1,
                    'a'..='z' | 'A'..='Z' => 2,
                    '0'..='9' => 4,
                    _ => 8,
                };
                classes |= class;
                len += 1;
                if class == if self.ru { 1 } else { 2 } {
                    native += 1
                }
            }
            if matches!(classes, 1 | 2 | 4) {
                clean += len
            }
            total += len
        }
        (clean as f32 + native as f32 * 0.05) / total.max(1) as f32
    }
    fn overlaps(&self, b: &Self) -> bool {
        self.ru != b.ru
            && self.x < b.right
            && self.right > b.x
            && (self.y - b.y).abs() < 0.6 * self.h.max(b.h)
    }
}
fn merge(mut lines: Vec<Line>) -> String {
    lines.sort_by(|a, b| b.score().total_cmp(&a.score()));
    let mut keep: Vec<Line> = vec![];
    for l in lines {
        if !keep.iter().any(|k| k.overlaps(&l)) {
            keep.push(l)
        }
    }
    keep.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    keep.into_iter()
        .map(|l| l.text)
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn ocr(img: &Frame) -> Result<String> {
    let max = OcrEngine::MaxImageDimension()? as i32;
    let writer = DataWriter::new()?;
    let (w, h) = if img.w.max(img.h) > max {
        let small = image::imageops::thumbnail(
            &img.rgba(),
            (img.w * max / img.w.max(img.h)).max(1) as u32,
            (img.h * max / img.w.max(img.h)).max(1) as u32,
        );
        let (w, h) = small.dimensions();
        let mut bgra = small.into_raw();
        for p in bgra.chunks_exact_mut(4) {
            p.swap(0, 2)
        }
        writer.WriteBytes(&bgra)?;
        (w as i32, h as i32)
    } else {
        writer.WriteBytes(img.bytes())?;
        (img.w, img.h)
    };
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        w,
        h,
    )?;
    let mut list = vec![];
    let mut found = false;
    for (tag, ru) in [("ru", true), ("en-US", false)] {
        let Ok(engine) =
            OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&HSTRING::from(tag))?)
        else {
            continue;
        };
        let result = engine.RecognizeAsync(&bitmap)?.join()?;
        found = true;
        for row in result.Lines()? {
            let (mut x, mut y, mut right, mut bottom) = (f32::MAX, f32::MAX, 0f32, 0f32);
            for word in row.Words()? {
                let rect = word.BoundingRect()?;
                x = x.min(rect.X);
                y = y.min(rect.Y);
                right = right.max(rect.X + rect.Width);
                bottom = bottom.max(rect.Y + rect.Height)
            }
            if right > x {
                list.push(Line {
                    text: row.Text()?.to_string(),
                    x,
                    right,
                    y: (y + bottom) / 2.,
                    h: bottom - y,
                    ru,
                })
            }
        }
    }
    if !found {
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_FAIL,
            "Нет языков для распознавания",
        ));
    }
    Ok(merge(list))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn columns_stay_separate() {
        let line = |x, ru, text: &str| Line {
            text: text.into(),
            x,
            right: x + 30.,
            y: 10.,
            h: 15.,
            ru,
        };
        assert_eq!(
            merge(vec![
                line(0., true, "Привет"),
                line(0., false, "np1bet"),
                line(100., false, "World")
            ]),
            "Привет\nWorld"
        )
    }
    #[test]
    fn qr_roundtrip() {
        let q = qrcode::QrCode::new("Остров").unwrap();
        let n = (q.width() + 8) * 5;
        let mut data = vec![255; n * n * 4];
        for y in 0..q.width() {
            for x in 0..q.width() {
                if q[(x, y)] == qrcode::Color::Dark {
                    for j in 0..5 {
                        let k = 4 * ((20 + y * 5 + j) * n + 20 + x * 5);
                        data[k..k + 20].fill(0)
                    }
                }
            }
        }
        assert_eq!(qr_bytes(&data, n, n).as_deref(), Some("Остров"))
    }
}
