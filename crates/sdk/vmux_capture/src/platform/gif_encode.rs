#[cfg(target_os = "macos")]
use std::borrow::Cow;
#[cfg(target_os = "macos")]
use std::io::Write;

#[cfg(target_os = "macos")]
use crossbeam_channel::Receiver;

use crate::CaptureSize;

#[derive(Clone, Copy)]
pub(crate) struct GifSampling {
    elapsed_ms: u64,
    last_sampled_ms: Option<u64>,
    fps: u32,
}

impl GifSampling {
    pub(crate) fn new(elapsed_ms: u64, last_sampled_ms: Option<u64>, fps: u32) -> Self {
        Self {
            elapsed_ms,
            last_sampled_ms,
            fps,
        }
    }

    pub(crate) fn should_sample(&self) -> bool {
        let interval = (1000 / self.fps.max(1)) as u64;
        match self.last_sampled_ms {
            None => true,
            Some(last) => self.elapsed_ms.saturating_sub(last) >= interval,
        }
    }
}

pub(crate) struct GifFrame {
    pub(crate) rgba: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

pub(crate) struct GifScaleInput {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bgra: Vec<u8>,
    pub(crate) max_edge: u32,
}

impl TryFrom<GifScaleInput> for GifFrame {
    type Error = ();

    fn try_from(input: GifScaleInput) -> Result<Self, Self::Error> {
        let mut rgba = vec![0u8; input.bgra.len()];
        for (index, pixel) in input.bgra.chunks_exact(4).enumerate() {
            let offset = index * 4;
            rgba[offset] = pixel[2];
            rgba[offset + 1] = pixel[1];
            rgba[offset + 2] = pixel[0];
            rgba[offset + 3] = pixel[3];
        }
        let image = image::RgbaImage::from_raw(input.width, input.height, rgba).ok_or(())?;
        let size = CaptureSize::new(image.width(), image.height()).downscaled(input.max_edge);
        let scaled = if (size.width, size.height) == image.dimensions() {
            image
        } else {
            image::imageops::resize(
                &image,
                size.width,
                size.height,
                image::imageops::FilterType::Triangle,
            )
        };
        let (width, height) = scaled.dimensions();
        Ok(Self {
            rgba: scaled.into_raw(),
            width,
            height,
        })
    }
}

#[cfg(target_os = "macos")]
pub(crate) struct GifEncoder {
    pub(crate) rx: Receiver<GifFrame>,
    pub(crate) fps: u32,
}

#[cfg(target_os = "macos")]
impl GifEncoder {
    pub(crate) fn run<W: Write>(
        self,
        open_writer: impl FnOnce() -> std::io::Result<W>,
    ) -> Result<(), String> {
        let mut open_writer = Some(open_writer);
        let mut encoder: Option<gif::Encoder<W>> = None;
        let mut canvas_size: Option<(u32, u32)> = None;
        let delay = (100 / self.fps.max(1)) as u16;
        while let Ok(incoming) = self.rx.recv() {
            let (rgba, width, height) = (incoming.rgba, incoming.width, incoming.height);
            if width == 0 || height == 0 {
                continue;
            }
            if encoder.is_none() {
                let open = open_writer
                    .take()
                    .ok_or_else(|| "GIF writer factory exhausted".to_string())?;
                let writer = open().map_err(|error| error.to_string())?;
                let mut value = gif::Encoder::new(writer, width as u16, height as u16, &[])
                    .map_err(|error| error.to_string())?;
                value
                    .set_repeat(gif::Repeat::Infinite)
                    .map_err(|error| error.to_string())?;
                encoder = Some(value);
                canvas_size = Some((width, height));
            }
            let Some(encoder) = encoder.as_mut() else {
                return Err("GIF encoder unavailable".into());
            };
            let (canvas_w, canvas_h) = canvas_size.unwrap_or((width, height));
            let pixels = if (width, height) == (canvas_w, canvas_h) {
                rgba
            } else {
                let Some(image) = image::RgbaImage::from_raw(width, height, rgba) else {
                    continue;
                };
                image::imageops::resize(
                    &image,
                    canvas_w,
                    canvas_h,
                    image::imageops::FilterType::Triangle,
                )
                .into_raw()
            };
            let quantizer = color_quant::NeuQuant::new(10, 256, &pixels);
            let indices = pixels
                .chunks_exact(4)
                .map(|pixel| quantizer.index_of(pixel) as u8)
                .collect();
            let mut frame = gif::Frame {
                width: canvas_w as u16,
                height: canvas_h as u16,
                delay,
                ..Default::default()
            };
            frame.buffer = Cow::Owned(indices);
            frame.palette = Some(quantizer.color_map_rgb());
            encoder
                .write_frame(&frame)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_scale_input_swaps_bgra_to_rgba() {
        let frame = GifFrame::try_from(GifScaleInput {
            width: 1,
            height: 1,
            bgra: vec![1, 2, 3, 4],
            max_edge: 800,
        })
        .unwrap();
        assert_eq!(frame.rgba, vec![3, 2, 1, 4]);
        assert_eq!((frame.width, frame.height), (1, 1));
    }

    #[test]
    fn gif_sampling_respects_fps() {
        assert!(GifSampling::new(0, None, 12).should_sample());
        assert!(!GifSampling::new(40, Some(0), 12).should_sample());
        assert!(GifSampling::new(90, Some(0), 12).should_sample());
    }
}
