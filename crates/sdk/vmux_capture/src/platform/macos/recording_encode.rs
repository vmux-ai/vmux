use std::path::PathBuf;
use std::sync::mpsc::SyncSender;
use std::time::Instant;

use objc2_av_foundation::AVAssetWriterStatus;
use objc2_core_media::{CMSampleBuffer, CMTime};
use vmux_ecs::time::Clock;

use super::av_writer::{AvWriter, AvWriterConfig, AvWriterFinish, SendCell};
use super::pixel_buffer::BgraPixelBuffer;
use crate::platform::gif_encode::{GifFrame, GifSampling, GifScaleInput};

pub(super) struct EncodeConfig {
    pub(super) temp_mp4: PathBuf,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) bitrate: i32,
    pub(super) start: Instant,
    pub(super) gif_tx: Option<SyncSender<GifFrame>>,
    pub(super) gif_fps: u32,
    pub(super) gif_max_edge: u32,
}

pub(super) struct EncodeState {
    writer: AvWriter,
    started_session: bool,
    pub(super) start: Instant,
    last_gif_ms: Option<u64>,
    gif_tx: Option<SyncSender<GifFrame>>,
    gif_fps: u32,
    gif_max_edge: u32,
    appended: u64,
    pub(super) paused: bool,
    finished: bool,
    pause_anchor: Option<CMTime>,
    pts_offset: CMTime,
}

impl TryFrom<EncodeConfig> for EncodeState {
    type Error = String;

    fn try_from(config: EncodeConfig) -> Result<Self, Self::Error> {
        let writer = AvWriter::try_from(&AvWriterConfig {
            path: config.temp_mp4,
            width: config.width,
            height: config.height,
            bitrate: config.bitrate,
        })?;
        Ok(Self {
            writer,
            started_session: false,
            start: config.start,
            last_gif_ms: None,
            gif_tx: config.gif_tx,
            gif_fps: config.gif_fps,
            gif_max_edge: config.gif_max_edge,
            appended: 0,
            paused: false,
            finished: false,
            pause_anchor: None,
            pts_offset: unsafe { CMTime::new(0, 1) },
        })
    }
}

impl<'a> Extend<&'a CMSampleBuffer> for EncodeState {
    fn extend<T: IntoIterator<Item = &'a CMSampleBuffer>>(&mut self, samples: T) {
        for sample in samples {
            if self.finished {
                return;
            }
            let Some(image_buffer) = (unsafe { sample.image_buffer() }) else {
                continue;
            };
            let pts = unsafe { sample.presentation_time_stamp() };

            if self.paused {
                if self.pause_anchor.is_none() {
                    self.pause_anchor = Some(pts);
                }
                continue;
            }
            if let Some(anchor) = self.pause_anchor.take() {
                let gap = unsafe { pts.subtract(anchor) };
                self.pts_offset = unsafe { self.pts_offset.add(gap) };
            }
            let adj = unsafe { pts.subtract(self.pts_offset) };

            if !self.started_session {
                unsafe { self.writer.writer.0.startSessionAtSourceTime(adj) };
                self.started_session = true;
            }
            if unsafe { self.writer.input.0.isReadyForMoreMediaData() }
                && unsafe {
                    self.writer
                        .adaptor
                        .0
                        .appendPixelBuffer_withPresentationTime(&image_buffer, adj)
                }
            {
                self.appended += 1;
            }

            if let Some(gif_tx) = self.gif_tx.clone() {
                let elapsed_ms = (&Clock::default() - self.start).as_millis() as u64;
                if bool::from(GifSampling {
                    elapsed_ms,
                    last_sampled_ms: self.last_gif_ms,
                    fps: self.gif_fps,
                }) {
                    self.last_gif_ms = Some(elapsed_ms);
                    if let Ok(bgra) = BgraPixelBuffer::try_from(&*image_buffer)
                        && let Ok(frame) = GifFrame::try_from(GifScaleInput {
                            width: bgra.width,
                            height: bgra.height,
                            bgra: bgra.bytes,
                            max_edge: self.gif_max_edge,
                        })
                    {
                        let _ = gif_tx.try_send(frame);
                    }
                }
            }
        }
    }
}

impl From<&mut EncodeState> for AvWriterFinish {
    fn from(state: &mut EncodeState) -> Self {
        state.finished = true;
        state.gif_tx = None;
        if state.appended > 0
            && unsafe { state.writer.writer.0.status() } == AVAssetWriterStatus::Writing
        {
            unsafe { state.writer.input.0.markAsFinished() };
        }
        Self {
            appended: state.appended,
            writer: SendCell(state.writer.writer.0.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use objc2_core_video::CVPixelBuffer;

    use super::*;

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

        let mut active = EncodeState::try_from(EncodeConfig {
            temp_mp4: dir.path().join("active.mp4"),
            width: 64,
            height: 64,
            bitrate: 500_000,
            start: Instant::from(&Clock::default()),
            gif_tx: None,
            gif_fps: 10,
            gif_max_edge: 64,
        })
        .unwrap();
        active.extend([sample.as_ref()]);
        assert!(active.started_session);
        assert_eq!(active.appended, 1);
        unsafe { active.writer.writer.0.cancelWriting() };

        let mut finished = EncodeState::try_from(EncodeConfig {
            temp_mp4: dir.path().join("finished.mp4"),
            width: 64,
            height: 64,
            bitrate: 500_000,
            start: Instant::from(&Clock::default()),
            gif_tx: None,
            gif_fps: 10,
            gif_max_edge: 64,
        })
        .unwrap();
        let handle = AvWriterFinish::from(&mut finished);
        unsafe { handle.writer.0.cancelWriting() };
        finished.extend([sample.as_ref()]);
        assert!(!finished.started_session);
        assert_eq!(finished.appended, 0);
    }
}
