use std::path::Path;

use vmux_path::AtomicFile;

use super::retention::CrashReportRetention;
use crate::jobs::{PurgedReports, ScannedReports, WrittenReport};
use crate::model::{CrashReport, CrashReportFormat, EncodedCrashReport, ScrubbedCrashReport};

pub(crate) struct CrashReportStore<'a>(pub(crate) &'a Path);

impl CrashReportStore<'_> {
    pub(crate) fn write(
        &self,
        max_retained: usize,
        format: CrashReportFormat,
        report: CrashReport,
    ) -> Result<WrittenReport, String> {
        let home_dir = vmux_path::UserHome::current()
            .map(|home| home.as_path().to_string_lossy().into_owned());
        let scrubbed = ScrubbedCrashReport::from((report, home_dir.as_deref())).0;
        let encoded = EncodedCrashReport::try_from((&scrubbed, format))?;
        std::fs::create_dir_all(self.0).map_err(|error| error.to_string())?;
        let mut safe_id = String::with_capacity(scrubbed.report_id.len());
        for ch in scrubbed.report_id.chars() {
            safe_id.push(if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                ch
            } else {
                '_'
            });
        }
        if safe_id.is_empty() {
            safe_id.push_str("crash");
        }
        let ext = match format {
            CrashReportFormat::Json => "json",
            CrashReportFormat::Ron => "ron",
        };
        let path = self.0.join(format!("{safe_id}.{ext}"));
        AtomicFile::write_private(&path, encoded.payload.as_bytes())
            .map_err(|error| error.to_string())?;
        let retained_reports = CrashReportRetention(self.0).read_and_prune(max_retained)?;
        Ok(WrittenReport {
            report_id: scrubbed.report_id,
            path,
            retained_reports,
        })
    }

    pub(crate) fn scan(&self, max_retained: usize) -> Result<ScannedReports, String> {
        if !self.0.exists() {
            return Ok(ScannedReports {
                reports: Vec::new(),
            });
        }
        Ok(ScannedReports {
            reports: CrashReportRetention(self.0).read_and_prune(max_retained)?,
        })
    }

    pub(crate) fn purge(&self) -> Result<PurgedReports, String> {
        if !self.0.exists() {
            return Ok(PurgedReports);
        }
        let entries = std::fs::read_dir(self.0).map_err(|error| error.to_string())?;
        for entry in entries.flatten() {
            let path = entry.path();
            if !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("json" | "ron")
            ) {
                continue;
            }
            if let Ok(meta) = std::fs::symlink_metadata(&path)
                && !meta.file_type().is_symlink()
                && meta.file_type().is_file()
            {
                let _ = std::fs::remove_file(&path);
            }
        }
        Ok(PurgedReports)
    }
}
