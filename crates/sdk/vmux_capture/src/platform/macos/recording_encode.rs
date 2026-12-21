use std::borrow::Cow;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crossbeam_channel::{Receiver, Sender};
use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAssetWriter, AVAssetWriterInput, AVAssetWriterInputPixelBufferAdaptor, AVFileTypeMPEG4,
    AVMediaTypeVideo, AVVideoAverageBitRateKey, AVVideoCodecKey, AVVideoCodecTypeH264,
    AVVideoCompressionPropertiesKey, AVVideoHeightKey, AVVideoWidthKey,
};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use super::Host;
use crate::CaptureSize;
use crate::recording::{BgraFrame, GifSampling};

pub(super) struct SendCell<T>(pub(super) T);
unsafe impl<T> Send for SendCell<T> {}
unsafe impl<T> Sync for SendCell<T> {}

pub(super) type GifMsg = (Vec<u8>, u32, u32);

pub(super) struct EncodeState {
    pub(super) writer: SendCell<Retained<AVAssetWriter>>,
    pub(super) input: SendCell<Retained<AVAssetWriterInput>>,
    adaptor: SendCell<Retained<AVAssetWriterInputPixelBufferAdaptor>>,
    started_session: bool,
    pub(super) start: Instant,
    last_gif_ms: Option<u64>,
    pub(super) gif_tx: Option<Sender<GifMsg>>,
    gif_fps: u32,
    gif_max_edge: u32,
    pub(super) appended: u64,
    pub(super) paused: bool,
    pub(super) finished: bool,
    pause_anchor: Option<CMTime>,
    pts_offset: CMTime,
}

impl EncodeState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        temp_mp4: &Path,
        width: u32,
        height: u32,
        bitrate: i32,
        start: Instant,
        gif_tx: Option<Sender<GifMsg>>,
        gif_fps: u32,
        gif_max_edge: u32,
    ) -> Result<Self, String> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&temp_mp4.to_string_lossy()));
        let file_type = unsafe { AVFileTypeMPEG4 }.ok_or("AVFileTypeMPEG4 unavailable")?;
        let writer = unsafe {
            AVAssetWriter::initWithURL_fileType_error(AVAssetWriter::alloc(), &url, file_type)
        }
        .map_err(|error| format!("AVAssetWriter init failed: {error:?}"))?;

        let codec_key = unsafe { AVVideoCodecKey }.ok_or("AVVideoCodecKey unavailable")?;
        let codec_h264 =
            unsafe { AVVideoCodecTypeH264 }.ok_or("AVVideoCodecTypeH264 unavailable")?;
        let width_key = unsafe { AVVideoWidthKey }.ok_or("AVVideoWidthKey unavailable")?;
        let height_key = unsafe { AVVideoHeightKey }.ok_or("AVVideoHeightKey unavailable")?;
        let compression_key = unsafe { AVVideoCompressionPropertiesKey }
            .ok_or("AVVideoCompressionPropertiesKey unavailable")?;
        let bitrate_key =
            unsafe { AVVideoAverageBitRateKey }.ok_or("AVVideoAverageBitRateKey unavailable")?;

        let bitrate_number = NSNumber::new_i32(bitrate);
        let compression = NSDictionary::<NSString, AnyObject>::from_slices(
            &[bitrate_key],
            &[AsRef::<AnyObject>::as_ref(&bitrate_number)],
        );
        let width_number = NSNumber::new_i32(width as i32);
        let height_number = NSNumber::new_i32(height as i32);
        let keys: [&NSString; 4] = [codec_key, width_key, height_key, compression_key];
        let objects: [&AnyObject; 4] = [
            AsRef::<AnyObject>::as_ref(codec_h264),
            AsRef::<AnyObject>::as_ref(&width_number),
            AsRef::<AnyObject>::as_ref(&height_number),
            AsRef::<AnyObject>::as_ref(&compression),
        ];
        let settings = NSDictionary::<NSString, AnyObject>::from_slices(&keys, &objects);

        let media_type = unsafe { AVMediaTypeVideo }.ok_or("AVMediaTypeVideo unavailable")?;
        let input = unsafe {
            AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                media_type,
                Some(&settings),
            )
        };
        unsafe { input.setExpectsMediaDataInRealTime(true) };
        let adaptor = unsafe {
            AVAssetWriterInputPixelBufferAdaptor::initWithAssetWriterInput_sourcePixelBufferAttributes(
                AVAssetWriterInputPixelBufferAdaptor::alloc(),
                &input,
                None,
            )
        };

        unsafe {
            writer.addInput(&input);
            if !writer.startWriting() {
                return Err("AVAssetWriter.startWriting failed".to_string());
            }
        }
        Ok(Self {
            writer: SendCell(writer),
            input: SendCell(input),
            adaptor: SendCell(adaptor),
            started_session: false,
            start,
            last_gif_ms: None,
            gif_tx,
            gif_fps,
            gif_max_edge,
            appended: 0,
            paused: false,
            finished: false,
            pause_anchor: None,
            pts_offset: unsafe { CMTime::new(0, 1) },
        })
    }
}

pub(super) trait SampleSink {
    fn append_sample(&mut self, sample: &CMSampleBuffer);
}

impl SampleSink for EncodeState {
    fn append_sample(&mut self, sample: &CMSampleBuffer) {
        if self.finished {
            return;
        }
        let Some(image_buffer) = (unsafe { sample.image_buffer() }) else {
            return;
        };
        let pts = unsafe { sample.presentation_time_stamp() };

        if self.paused {
            if self.pause_anchor.is_none() {
                self.pause_anchor = Some(pts);
            }
            return;
        }
        if let Some(anchor) = self.pause_anchor.take() {
            let gap = unsafe { pts.subtract(anchor) };
            self.pts_offset = unsafe { self.pts_offset.add(gap) };
        }
        let adj = unsafe { pts.subtract(self.pts_offset) };

        if !self.started_session {
            unsafe { self.writer.0.startSessionAtSourceTime(adj) };
            self.started_session = true;
        }
        if unsafe { self.input.0.isReadyForMoreMediaData() } {
            let appended = unsafe {
                self.adaptor
                    .0
                    .appendPixelBuffer_withPresentationTime(&image_buffer, adj)
            };
            if appended {
                self.appended += 1;
            }
        }

        if let Some(gif_tx) = self.gif_tx.clone() {
            let elapsed_ms = Host::elapsed_ms(self.start);
            if GifSampling::new(elapsed_ms, self.last_gif_ms, self.gif_fps).should_sample() {
                self.last_gif_ms = Some(elapsed_ms);
                let scaler = FrameScaler {
                    max_edge: self.gif_max_edge,
                };
                if let Some(frame) = scaler.rgba(&image_buffer) {
                    let _ = gif_tx.try_send(frame);
                }
            }
        }
    }
}

struct PixelBufferLayout {
    width: usize,
    height: usize,
    stride: usize,
}

impl PixelBufferLayout {
    fn validated(&self) -> Option<(u32, u32, usize, usize)> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        let width = u32::try_from(self.width).ok()?;
        let height = u32::try_from(self.height).ok()?;
        let row_bytes = self.width.checked_mul(4)?;
        if self.stride < row_bytes {
            return None;
        }
        let total_bytes = row_bytes.checked_mul(self.height)?;
        let source_bytes = self.stride.checked_mul(self.height)?;
        if total_bytes > isize::MAX as usize || source_bytes > isize::MAX as usize {
            return None;
        }
        Some((width, height, row_bytes, total_bytes))
    }
}

struct FrameScaler {
    max_edge: u32,
}

impl FrameScaler {
    fn rgba(&self, pixel_buffer: &CVPixelBuffer) -> Option<(Vec<u8>, u32, u32)> {
        let (width, height, bgra) = unsafe {
            if CVPixelBufferLockBaseAddress(pixel_buffer, CVPixelBufferLockFlags::ReadOnly) != 0 {
                return None;
            }
            let layout = PixelBufferLayout {
                width: CVPixelBufferGetWidth(pixel_buffer),
                height: CVPixelBufferGetHeight(pixel_buffer),
                stride: CVPixelBufferGetBytesPerRow(pixel_buffer),
            };
            let base = CVPixelBufferGetBaseAddress(pixel_buffer) as *const u8;
            let copied = if base.is_null() {
                None
            } else {
                layout
                    .validated()
                    .map(|(width, height, row_bytes, total_bytes)| {
                        let mut bgra = vec![0u8; total_bytes];
                        for row in 0..height as usize {
                            let src = base.add(row * layout.stride);
                            let dst = bgra.as_mut_ptr().add(row * row_bytes);
                            std::ptr::copy_nonoverlapping(src, dst, row_bytes);
                        }
                        (width, height, bgra)
                    })
            };
            CVPixelBufferUnlockBaseAddress(pixel_buffer, CVPixelBufferLockFlags::ReadOnly);
            copied?
        };
        let rgba = BgraFrame::new(bgra).rgba();
        let image = image::RgbaImage::from_raw(width, height, rgba)?;
        let size = CaptureSize::new(image.width(), image.height()).downscaled(self.max_edge);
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
        Some((scaled.into_raw(), width, height))
    }
}

pub(super) struct GifEncoder {
    pub(super) path: PathBuf,
    pub(super) rx: Receiver<GifMsg>,
    pub(super) fps: u32,
}

impl GifEncoder {
    pub(super) fn run(self) -> Result<(), String> {
        let mut encoder: Option<gif::Encoder<BufWriter<File>>> = None;
        let mut canvas_size: Option<(u32, u32)> = None;
        let delay = (100 / self.fps.max(1)) as u16;
        while let Ok((rgba, width, height)) = self.rx.recv() {
            if width == 0 || height == 0 {
                continue;
            }
            if encoder.is_none() {
                let file = File::create(&self.path).map_err(|error| error.to_string())?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    const PIXEL_FORMAT_BGRA: u32 = 0x4247_5241;

    #[repr(C)]
    struct SampleTimingInfo {
        duration: CMTime,
        presentation_time_stamp: CMTime,
        decode_time_stamp: CMTime,
    }

    unsafe extern "C" {
        fn CVPixelBufferCreate(
            allocator: *const c_void,
            width: usize,
            height: usize,
            pixel_format_type: u32,
            pixel_buffer_attributes: *const c_void,
            pixel_buffer_out: *mut *mut CVPixelBuffer,
        ) -> i32;
        fn CMVideoFormatDescriptionCreateForImageBuffer(
            allocator: *const c_void,
            image_buffer: *const CVPixelBuffer,
            format_description_out: *mut *mut c_void,
        ) -> i32;
        fn CMSampleBufferCreateReadyWithImageBuffer(
            allocator: *const c_void,
            image_buffer: *const CVPixelBuffer,
            format_description: *const c_void,
            sample_timing: *const SampleTimingInfo,
            sample_buffer_out: *mut *mut CMSampleBuffer,
        ) -> i32;
        fn CFRelease(cf: *const c_void);
    }

    struct TestSampleBuffer {
        pixel_buffer: *mut CVPixelBuffer,
        format: *mut c_void,
        sample: *mut CMSampleBuffer,
    }

    impl TestSampleBuffer {
        fn new(width: usize, height: usize) -> Self {
            let mut pixel_buffer = null_mut();
            let status = unsafe {
                CVPixelBufferCreate(
                    null(),
                    width,
                    height,
                    PIXEL_FORMAT_BGRA,
                    null(),
                    &mut pixel_buffer,
                )
            };
            assert_eq!(status, 0);
            let mut format = null_mut();
            let status = unsafe {
                CMVideoFormatDescriptionCreateForImageBuffer(null(), pixel_buffer, &mut format)
            };
            assert_eq!(status, 0);
            let timing = SampleTimingInfo {
                duration: unsafe { CMTime::new(1, 30) },
                presentation_time_stamp: unsafe { CMTime::new(0, 30) },
                decode_time_stamp: unsafe { CMTime::new(0, 30) },
            };
            let mut sample = null_mut();
            let status = unsafe {
                CMSampleBufferCreateReadyWithImageBuffer(
                    null(),
                    pixel_buffer,
                    format,
                    &timing,
                    &mut sample,
                )
            };
            assert_eq!(status, 0);
            Self {
                pixel_buffer,
                format,
                sample,
            }
        }

        fn as_ref(&self) -> &CMSampleBuffer {
            unsafe { &*self.sample }
        }
    }

    impl Drop for TestSampleBuffer {
        fn drop(&mut self) {
            unsafe {
                CFRelease(self.sample.cast());
                CFRelease(self.format);
                CFRelease(self.pixel_buffer.cast());
            }
        }
    }

    #[test]
    fn append_sample_ignores_late_frames_after_writer_is_finished() {
        let dir = tempfile::tempdir().unwrap();
        let sample = TestSampleBuffer::new(64, 64);

        let mut active = EncodeState::new(
            &dir.path().join("active.mp4"),
            64,
            64,
            500_000,
            Instant::now(),
            None,
            10,
            64,
        )
        .unwrap();
        active.append_sample(sample.as_ref());
        assert!(active.started_session);
        assert_eq!(active.appended, 1);
        unsafe { active.writer.0.cancelWriting() };

        let mut finished = EncodeState::new(
            &dir.path().join("finished.mp4"),
            64,
            64,
            500_000,
            Instant::now(),
            None,
            10,
            64,
        )
        .unwrap();
        finished.finished = true;
        unsafe { finished.writer.0.cancelWriting() };
        finished.append_sample(sample.as_ref());
        assert!(!finished.started_session);
        assert_eq!(finished.appended, 0);
    }

    #[test]
    fn pixel_buffer_layout_rejects_short_stride_zero_dimensions_and_overflow() {
        assert_eq!(
            PixelBufferLayout {
                width: 64,
                height: 32,
                stride: 256,
            }
            .validated(),
            Some((64, 32, 256, 8192))
        );
        assert_eq!(
            PixelBufferLayout {
                width: 64,
                height: 32,
                stride: 320,
            }
            .validated(),
            Some((64, 32, 256, 8192))
        );
        assert_eq!(
            PixelBufferLayout {
                width: 64,
                height: 32,
                stride: 255,
            }
            .validated(),
            None
        );
        assert_eq!(
            PixelBufferLayout {
                width: 0,
                height: 32,
                stride: 256,
            }
            .validated(),
            None
        );
        assert_eq!(
            PixelBufferLayout {
                width: 64,
                height: 0,
                stride: 256,
            }
            .validated(),
            None
        );
        assert_eq!(
            PixelBufferLayout {
                width: usize::MAX / 2,
                height: 2,
                stride: usize::MAX,
            }
            .validated(),
            None
        );
        assert_eq!(
            PixelBufferLayout {
                width: u32::MAX as usize,
                height: u32::MAX as usize,
                stride: (u32::MAX as usize) * 4,
            }
            .validated(),
            None
        );
    }
}
