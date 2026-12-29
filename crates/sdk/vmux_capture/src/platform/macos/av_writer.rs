use std::path::PathBuf;

use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAssetWriter, AVAssetWriterInput, AVAssetWriterInputPixelBufferAdaptor, AVFileTypeMPEG4,
    AVMediaTypeVideo, AVVideoAverageBitRateKey, AVVideoCodecKey, AVVideoCodecTypeH264,
    AVVideoCompressionPropertiesKey, AVVideoHeightKey, AVVideoWidthKey,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

pub(super) struct SendCell<T>(pub(super) T);

unsafe impl<T> Send for SendCell<T> {}

unsafe impl<T> Sync for SendCell<T> {}

pub(super) struct AvWriterConfig {
    pub(super) path: PathBuf,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) bitrate: i32,
}

pub(super) struct AvWriter {
    pub(super) writer: SendCell<Retained<AVAssetWriter>>,
    pub(super) input: SendCell<Retained<AVAssetWriterInput>>,
    pub(super) adaptor: SendCell<Retained<AVAssetWriterInputPixelBufferAdaptor>>,
}

impl TryFrom<&AvWriterConfig> for AvWriter {
    type Error = String;

    fn try_from(config: &AvWriterConfig) -> Result<Self, Self::Error> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&config.path.to_string_lossy()));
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

        let bitrate_number = NSNumber::new_i32(config.bitrate);
        let compression = NSDictionary::<NSString, AnyObject>::from_slices(
            &[bitrate_key],
            &[AsRef::<AnyObject>::as_ref(&bitrate_number)],
        );
        let width_number = NSNumber::new_i32(config.width as i32);
        let height_number = NSNumber::new_i32(config.height as i32);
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
        })
    }
}

pub(super) struct AvWriterFinish {
    pub(super) appended: u64,
    pub(super) writer: SendCell<Retained<AVAssetWriter>>,
}

impl Clone for AvWriterFinish {
    fn clone(&self) -> Self {
        Self {
            appended: self.appended,
            writer: SendCell(self.writer.0.clone()),
        }
    }
}
