#[cfg(target_os = "macos")]
use std::borrow::Cow;
#[cfg(target_os = "macos")]
use std::io::{self, Write};
#[cfg(target_os = "macos")]
use std::sync::mpsc::Receiver;

use image::imageops::{self, FilterType};

use crate::Size;

#[derive(Clone, Copy)]
pub(crate) struct GifSampling {
    pub(crate) elapsed_ms: u64,
    pub(crate) last_sampled_ms: Option<u64>,
    pub(crate) fps: u32,
}

impl From<GifSampling> for bool {
    fn from(sampling: GifSampling) -> Self {
        let interval = (1000 / sampling.fps.max(1)) as u64;
        match sampling.last_sampled_ms {
            None => true,
            Some(last) => sampling.elapsed_ms.saturating_sub(last) >= interval,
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
        let size = Size::from((Size::from((image.width(), image.height())), input.max_edge));
        let scaled = if (size.width, size.height) == image.dimensions() {
            image
        } else {
            imageops::resize(&image, size.width, size.height, FilterType::Triangle)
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
#[derive(Clone, Copy)]
pub(crate) struct GifEncoded;

#[cfg(target_os = "macos")]
impl<W: Write, F: FnOnce() -> io::Result<W>> TryFrom<(GifEncoder, F)> for GifEncoded {
    type Error = String;

    fn try_from((gif_encoder, open_writer): (GifEncoder, F)) -> Result<Self, Self::Error> {
        let mut open_writer = Some(open_writer);
        let mut encoder: Option<gif::Encoder<W>> = None;
        let mut canvas_size: Option<(u32, u32)> = None;
        let delay = (100 / gif_encoder.fps.max(1)) as u16;
        while let Ok(incoming) = gif_encoder.rx.recv() {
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
                imageops::resize(&image, canvas_w, canvas_h, FilterType::Triangle).into_raw()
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
        Ok(Self)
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
        assert!(bool::from(GifSampling {
            elapsed_ms: 0,
            last_sampled_ms: None,
            fps: 12,
        }));
        assert!(!bool::from(GifSampling {
            elapsed_ms: 40,
            last_sampled_ms: Some(0),
            fps: 12,
        }));
        assert!(bool::from(GifSampling {
            elapsed_ms: 90,
            last_sampled_ms: Some(0),
            fps: 12,
        }));
    }
}
