use std::borrow::Cow;
use std::fs::{File, OpenOptions};
use std::io::BufWriter;
use std::path::PathBuf;

use crossbeam_channel::Receiver;

use crate::CaptureSize;
use crate::recording::BgraFrame;

#[allow(dead_code)]
pub(crate) struct GifFrame {
    pub(crate) rgba: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[allow(dead_code)]
pub(crate) struct GifScaleInput {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bgra: Vec<u8>,
    pub(crate) max_edge: u32,
}

impl TryFrom<GifScaleInput> for GifFrame {
    type Error = ();

    fn try_from(input: GifScaleInput) -> Result<Self, Self::Error> {
        let rgba = BgraFrame::new(input.bgra).rgba();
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

#[allow(dead_code)]
pub(crate) struct GifEncoder {
    pub(crate) path: PathBuf,
    pub(crate) rx: Receiver<GifFrame>,
    pub(crate) fps: u32,
}

#[allow(dead_code)]
impl GifEncoder {
    pub(crate) fn run(self) -> Result<(), String> {
        let mut encoder: Option<gif::Encoder<BufWriter<File>>> = None;
        let mut canvas_size: Option<(u32, u32)> = None;
        let delay = (100 / self.fps.max(1)) as u16;
        while let Ok(incoming) = self.rx.recv() {
            let (rgba, width, height) = (incoming.rgba, incoming.width, incoming.height);
            if width == 0 || height == 0 {
                continue;
            }
            if encoder.is_none() {
                let file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&self.path)
                    .map_err(|error| error.to_string())?;
                let writer = BufWriter::new(file);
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
