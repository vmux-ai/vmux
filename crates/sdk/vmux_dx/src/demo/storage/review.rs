use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use crate::demo::run::review::DemoReviewError;

pub(crate) struct ReviewDirectory<'a>(pub(crate) &'a Path);

impl ReviewDirectory<'_> {
    pub(crate) fn create_all(&self) -> Result<(), DemoReviewError> {
        fs::create_dir_all(self.0)
            .map_err(|error| DemoReviewError::Io(self.0.to_path_buf(), error.to_string()))
    }

    pub(crate) fn file_info(&self) -> (bool, u64) {
        let meta = fs::metadata(self.0).ok();
        let exists = meta.as_ref().is_some_and(|m| m.is_file());
        let bytes = meta.map_or(0, |m| m.len());
        (exists, bytes)
    }
}

pub(crate) struct KeyframeExtractor<'a>(pub(crate) &'a Path);

impl KeyframeExtractor<'_> {
    pub(crate) fn extract(
        &self,
        slug: &str,
        chapter_index: usize,
        start_sec: f64,
        video: &Path,
        dst: &Path,
    ) -> Result<bool, DemoReviewError> {
        let ss = format!("{:.3}", start_sec.max(0.0));
        let out = Command::new(self.0)
            .args(["-y", "-loglevel", "error", "-ss", &ss, "-i"])
            .arg(video)
            .args(["-frames:v", "1", "-q:v", "2"])
            .arg(dst)
            .output();
        match out {
            Ok(output) if output.status.success() && dst.is_file() => Ok(true),
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                let detail = if stderr.is_empty() {
                    format!("exit {}", output.status.code().unwrap_or(1))
                } else {
                    stderr
                };
                Err(DemoReviewError::FfmpegFailed(
                    slug.to_owned(),
                    chapter_index,
                    detail,
                ))
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(DemoReviewError::FfmpegFailed(
                slug.to_owned(),
                chapter_index,
                error.to_string(),
            )),
        }
    }
}
