use crate::{
    create_file, fail,
    frame::{Area, Frame},
    Event, Notice, Res,
};
use image::codecs::gif::{GifEncoder, Repeat};
use serde_json::Value;
use std::{
    io::Write,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{Result, GUID, HSTRING},
    Win32::Media::MediaFoundation::*,
};

struct Media;
impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}
struct Mp4 {
    sink: IMFSinkWriter,
    stream: u32,
    _media: Media,
}
fn pair(a: i32, b: i32) -> u64 {
    (a as u64) << 32 | b as u64
}
impl Mp4 {
    fn new(path: &std::path::Path, area: Area, fps: i32, quality: bool) -> Result<Self> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let media = Media;
            let sink = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, None)?;
            let setup = |subtype: &GUID| -> Result<IMFMediaType> {
                let ty = MFCreateMediaType()?;
                ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                ty.SetGUID(&MF_MT_SUBTYPE, subtype)?;
                ty.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                ty.SetUINT64(&MF_MT_FRAME_SIZE, pair(area.w, area.h))?;
                ty.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
                ty.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
                Ok(ty)
            };
            let output = setup(&MFVideoFormat_H264)?;
            output.SetUINT32(
                &MF_MT_AVG_BITRATE,
                if quality { 14_000_000 } else { 6_000_000 } * (fps as u32 / 30),
            )?;
            let stream = sink.AddStream(&output)?;
            let input = setup(&MFVideoFormat_RGB32)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, area.w as u32 * 4)?;
            sink.SetInputMediaType(stream, &input, None)?;
            sink.BeginWriting()?;
            Ok(Self {
                sink,
                stream,
                _media: media,
            })
        }
    }
    fn write(&self, img: &Frame, elapsed: Duration, duration: Duration) -> Result<()> {
        let bytes = img.bytes();
        unsafe {
            let buf = MFCreateMemoryBuffer(bytes.len() as u32)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            buf.Unlock()?;
            buf.SetCurrentLength(bytes.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime((elapsed.as_nanos() / 100) as i64)?;
            sample.SetSampleDuration((duration.as_nanos() / 100) as i64)?;
            self.sink.WriteSample(self.stream, &sample)
        }
    }
}

/// GIF считает в сотых долях секунды: округляем метки времени, чтобы не копить сдвиг.
fn delay(from: Duration, to: Duration) -> Duration {
    let tick = |d: Duration| (d.as_millis() as u64 + 5) / 10;
    Duration::from_millis(tick(to).saturating_sub(tick(from)).max(2) * 10)
}

fn gif_frame(img: image::RgbaImage, delay: Duration) -> image::Frame {
    let (w, h) = img.dimensions();
    let ratio = (w as f32 / 800.).max(h as f32 / 1000.).max(1.);
    let small = if ratio > 1. {
        image::imageops::thumbnail(
            &img,
            (w as f32 / ratio).round().max(1.) as u32,
            (h as f32 / ratio).round().max(1.) as u32,
        )
    } else {
        img
    };
    image::Frame::from_parts(
        small,
        0,
        0,
        image::Delay::from_numer_denom_ms(delay.as_millis() as u32, 1),
    )
}

pub(crate) fn run(
    mut area: Area,
    cfg: &Value,
    events: &Sender<Event>,
    stop: &AtomicBool,
) -> Res<()> {
    area.w &= !1;
    area.h &= !1;
    if area.w < 16 || area.h < 16 {
        return Err("Слишком маленькая область для записи".into());
    }
    let mut image = Frame::new(area.w, area.h)?;
    let gif = cfg["recordGif"].as_bool().unwrap_or(false);
    let fps = if gif {
        12
    } else if cfg["recordFps"].as_u64().unwrap_or(30) >= 45 {
        60
    } else {
        30
    };
    let quality = cfg["recordHighQuality"].as_bool().unwrap_or(false);
    let (path, file) = create_file(cfg, if gif { "gif" } else { "mp4" })?;
    let mut empty = false;
    let result = (|| -> Res<()> {
        let mut gif_writer = None;
        let mut mp4 = None;
        if gif {
            let mut enc = GifEncoder::new_with_speed(std::io::BufWriter::new(file), 20);
            enc.set_repeat(Repeat::Infinite).map_err(fail)?;
            gif_writer = Some(enc);
        } else {
            drop(file);
            mp4 = Some(Mp4::new(&path, area, fps, quality).map_err(fail)?)
        }
        let interval = Duration::from_secs_f64(1. / fps as f64);
        std::thread::sleep(Duration::from_millis(160));
        let start = Instant::now();
        let _ = events.send(Event::Started(start));
        let mut next = Duration::ZERO;
        let mut count = 0;
        // Задержка кадра GIF известна только после прихода следующего.
        let mut held: Option<(image::RgbaImage, Duration)> = None;
        let mut failure = None;
        while !stop.load(Ordering::Acquire) && (!gif || start.elapsed() < Duration::from_secs(60)) {
            std::thread::sleep(next.saturating_sub(start.elapsed()));
            if stop.load(Ordering::Acquire) {
                break;
            }
            let captured = image.capture(area, true);
            let elapsed = start.elapsed();
            next = (next + interval).max(elapsed);
            // Неудачный кадр (смена экрана, запрос прав) пропускаем.
            if let Err(e) = captured {
                failure = Some(e);
                continue;
            }
            if let Some(writer) = &mut gif_writer {
                if let Some((frame, at)) = held.replace((image.rgba(), elapsed)) {
                    if let Err(e) = writer.encode_frame(gif_frame(frame, delay(at, elapsed))) {
                        failure = Some(fail(e));
                        continue;
                    }
                }
            }
            if let Some(writer) = &mp4 {
                if let Err(e) = writer.write(&image, elapsed, interval) {
                    failure = Some(fail(e));
                    continue;
                }
            }
            count += 1;
        }
        if let (Some(writer), Some((frame, at))) = (&mut gif_writer, held) {
            writer
                .encode_frame(gif_frame(frame, delay(at, start.elapsed())))
                .map_err(fail)?;
        }
        let finalized = mp4.map(|writer| unsafe { writer.sink.Finalize() });
        drop(gif_writer);
        if count == 0 {
            empty = true;
            return Err(failure.unwrap_or_else(|| "Запись отменена".into()));
        }
        if let Some(result) = finalized {
            result.map_err(fail)?
        }
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|mut f| {
                f.flush()?;
                f.sync_all()
            })
            .map_err(fail)?;
        Ok(())
    })();
    if result.is_err() && (empty || path.metadata().is_ok_and(|m| m.len() == 0)) {
        let _ = std::fs::remove_file(&path);
    }
    result?;
    let _ = events.send(Event::Notice(Notice {
        text: format!("Запись сохранена · {}", path.display()),
        open: Some(path.display().to_string()),
    }));
    Ok(())
}
#[test]
fn gif_in_memory() {
    let mut bytes = vec![];
    {
        let mut enc = GifEncoder::new(&mut bytes);
        enc.set_repeat(Repeat::Infinite).unwrap();
        for n in 0..3 {
            enc.encode_frame(gif_frame(
                image::RgbaImage::from_pixel(800, 16, image::Rgba([n, 10, 20, 255])),
                Duration::from_millis(80),
            ))
            .unwrap();
        }
    }
    use image::AnimationDecoder;
    let frames = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0].delay().numer_denom_ms(), (80, 1))
}
