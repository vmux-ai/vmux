use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use crate::demo::run::review::DemoReviewError;

pub(crate) struct ReviewDirectory<'a>(pub(crate) &'a Path);

impl TryFrom<ReviewDirectory<'_>> for () {
    type Error = DemoReviewError;

    fn try_from(dir: ReviewDirectory<'_>) -> Result<Self, Self::Error> {
        fs::create_dir_all(dir.0)
            .map_err(|error| DemoReviewError::Io(dir.0.to_path_buf(), error.to_string()))
    }
}

impl From<ReviewDirectory<'_>> for (bool, u64) {
    fn from(dir: ReviewDirectory<'_>) -> Self {
        let meta = fs::metadata(dir.0).ok();
        let exists = meta.as_ref().is_some_and(|m| m.is_file());
        let bytes = meta.map_or(0, |m| m.len());
        (exists, bytes)
    }
}

pub(crate) struct KeyframeExtractor<'a> {
    pub(crate) bin: &'a Path,
    pub(crate) slug: &'a str,
    pub(crate) chapter_index: usize,
    pub(crate) start_sec: f64,
    pub(crate) video: &'a Path,
    pub(crate) dst: &'a Path,
}

impl TryFrom<KeyframeExtractor<'_>> for bool {
    type Error = DemoReviewError;

    fn try_from(extractor: KeyframeExtractor<'_>) -> Result<Self, Self::Error> {
        let ss = format!("{:.3}", extractor.start_sec.max(0.0));
        let out = Command::new(extractor.bin)
            .args(["-y", "-loglevel", "error", "-ss", &ss, "-i"])
            .arg(extractor.video)
            .args(["-frames:v", "1", "-q:v", "2"])
            .arg(extractor.dst)
            .output();
        match out {
            Ok(output) if output.status.success() && extractor.dst.is_file() => Ok(true),
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                let detail = if stderr.is_empty() {
                    format!("exit {}", output.status.code().unwrap_or(1))
                } else {
                    stderr
                };
                Err(DemoReviewError::FfmpegFailed(
                    extractor.slug.to_owned(),
                    extractor.chapter_index,
                    detail,
                ))
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(DemoReviewError::FfmpegFailed(
                extractor.slug.to_owned(),
                extractor.chapter_index,
                error.to_string(),
            )),
        }
    }
}
