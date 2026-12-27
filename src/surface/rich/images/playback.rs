//! Decode composited animation frames on the existing image worker. Only
//! visible pictures request more paint. An oversized animation keeps its
//! already decoded first frame and never partially loops.
use super::{ImageFormat, MAX_BYTES, allowed};
use gpui::Window;
use image::{
    AnimationDecoder, Frame, ImageDecoder, Limits,
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
    metadata::LoopCount,
};
use std::{
    io::Cursor,
    sync::OnceLock,
    time::{Duration, Instant},
};

const MAX_FRAMES: usize = 240;
const FULL_BYTES: usize = 64 * 1024 * 1024;

pub(in crate::surface::rich) struct Playback {
    ends: Vec<Duration>,
    loops: LoopCount,
    started: OnceLock<Instant>,
}

impl Playback {
    fn new(frames: &[Frame], loops: LoopCount) -> Self {
        let mut elapsed = Duration::ZERO;
        let ends = frames
            .iter()
            .map(|frame| {
                let duration = Duration::from(frame.delay());
                // Browser-compatible fallback for old GIFs with zero or 10 ms delays.
                elapsed += if duration <= Duration::from_millis(10) {
                    Duration::from_millis(100)
                } else {
                    duration
                };
                elapsed
            })
            .collect();
        Self {
            ends,
            loops,
            started: OnceLock::new(),
        }
    }

    fn position(&self, elapsed: Duration) -> (usize, bool) {
        let cycle = self.ends.last().unwrap().as_nanos();
        if let LoopCount::Finite(count) = self.loops
            && elapsed.as_nanos() / cycle >= u128::from(count.get())
        {
            return (self.ends.len() - 1, false);
        }
        let offset = elapsed.as_nanos() % cycle;
        (
            self.ends.partition_point(|end| end.as_nanos() <= offset),
            true,
        )
    }

    pub(in crate::surface::rich) fn frame(&self, w: &Window, reduce_motion: bool) -> usize {
        if reduce_motion {
            return 0;
        }
        let elapsed = self.started.get_or_init(Instant::now).elapsed();
        let (index, playing) = self.position(elapsed);
        if playing {
            w.request_animation_frame();
        }
        index
    }
}

fn frames<'a>(
    decoder: impl AnimationDecoder<'a> + 'a,
    dimensions: (u32, u32),
    limit: usize,
) -> Option<(Vec<Frame>, Playback)> {
    let loops = decoder.loop_count();
    let mut budget = limit.min(FULL_BYTES);
    let per_frame = dimensions.0 as usize * dimensions.1 as usize * 4;
    if per_frame > budget / 2 {
        return None;
    }
    let mut decoded = Vec::new();
    for frame in decoder.into_frames() {
        let mut frame = frame.ok()?;
        if decoded.len() == MAX_FRAMES || frame.buffer().dimensions() != dimensions {
            return None;
        }
        budget = budget.checked_sub(frame.buffer().len())?;
        for pixel in frame.buffer_mut().as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        decoded.push(frame);
    }
    if decoded.len() < 2 {
        return None;
    }
    let timer = Playback::new(&decoded, loops);
    Some((decoded, timer))
}

pub(in crate::surface::rich) fn decode(
    data: &[u8],
    dimensions: (u32, u32),
    budget: usize,
) -> Option<(Vec<Frame>, Playback)> {
    if data.len() > MAX_BYTES || !allowed(dimensions.0, dimensions.1) {
        return None;
    }
    let cursor = Cursor::new(data);
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(FULL_BYTES as u64);
    // The static decoder already validated dimensions before this second
    // pass. Set limits on each animation decoder before requesting frames.
    match image::guess_format(data).ok()? {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(cursor).ok()?;
            decoder.set_limits(limits).ok()?;
            frames(decoder, dimensions, budget)
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(cursor).ok()?;
            if !decoder.has_animation() {
                return None;
            }
            decoder.set_limits(limits).ok()?;
            frames(decoder, dimensions, budget)
        }
        ImageFormat::Png => {
            let decoder = PngDecoder::with_limits(cursor, limits).ok()?;
            if !decoder.is_apng().ok()? {
                return None;
            }
            frames(decoder.apng().ok()?, dimensions, budget)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{
        Delay, Rgba, RgbaImage,
        codecs::gif::{GifEncoder, Repeat},
    };

    fn frame(red: u8, ms: u32) -> Frame {
        Frame::from_parts(
            RgbaImage::from_pixel(2, 1, Rgba([red, 3, 5, 255])),
            0,
            0,
            Delay::from_numer_denom_ms(ms, 1),
        )
    }

    #[test]
    fn gif_bgra_timing_first_frame_and_memory_fallback_are_consistent() {
        let mut data = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut data);
            encoder.set_repeat(Repeat::Infinite).unwrap();
            encoder
                .encode_frames([frame(200, 80), frame(22, 200)])
                .unwrap();
        }
        let (frames, playback) = decode(&data, (2, 1), 16).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].buffer().get_pixel(0, 0).0, [5, 3, 200, 255]);
        assert_eq!(frames[1].buffer().get_pixel(0, 0).0, [5, 3, 22, 255]);
        for (elapsed, index) in [(0, 0), (79, 0), (80, 1), (279, 1), (280, 0), (641, 1)] {
            assert_eq!(
                playback.position(Duration::from_millis(elapsed)),
                (index, true)
            );
        }
        assert!(decode(&data, (2, 1), 15).is_none());
        assert!(decode(&data, (2, 2), 128).is_none());
        let pixels = super::super::decode(&data, true).unwrap().0;
        let picture = crate::surface::rich::objects::Picture::preview(pixels, &data);
        assert_eq!(picture.bytes(), 16);
        assert_eq!(picture.image.frame_count(), 2);
        assert_eq!(picture.fit(1., 1.).image.id, picture.image.id);
    }

    #[test]
    fn short_delays_cannot_spin_and_finite_playback_holds_the_final_frame() {
        let frames = [frame(25, 0), frame(210, 10)];
        let timer = Playback::new(&frames, LoopCount::Finite(2.try_into().unwrap()));
        assert_eq!(timer.position(Duration::from_millis(199)), (1, true));
        assert_eq!(timer.position(Duration::from_millis(200)), (0, true));
        assert_eq!(timer.position(Duration::from_millis(400)), (1, false));
    }
}
