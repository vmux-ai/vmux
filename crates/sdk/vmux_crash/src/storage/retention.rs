use std::path::Path;

use vmux_path::BoundedFile;

use crate::model::{CrashReport, CrashReportFormat, CrashReportSummary, EncodedCrashReport};

const MAX_CRASH_REPORT_BYTES: u64 = 4 * 1024 * 1024;

pub(super) struct CrashReportRetention<'a>(pub(super) &'a Path);

impl CrashReportRetention<'_> {
    pub(super) fn read_and_prune(
        &self,
        max_retained: usize,
    ) -> Result<Vec<CrashReportSummary>, String> {
        let entries = std::fs::read_dir(self.0).map_err(|error| error.to_string())?;
        let mut summaries = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let format = match path.extension().and_then(|ext| ext.to_str()) {
                Some("json") => CrashReportFormat::Json,
                Some("ron") => CrashReportFormat::Ron,
                _ => continue,
            };
            let Ok(payload) = BoundedFile::read_regular_to_string(&path, MAX_CRASH_REPORT_BYTES)
            else {
                continue;
            };
            let Ok(report) = CrashReport::try_from(&EncodedCrashReport { format, payload }) else {
                continue;
            };
            summaries.push(CrashReportSummary {
                report_id: report.report_id,
                path,
                app_name: report.app_name,
                app_version: report.app_version,
                message: report.message,
                timestamp_unix_secs: report.timestamp_unix_secs,
            });
        }
        summaries.sort_by(|left, right| {
            right
                .timestamp_unix_secs
                .cmp(&left.timestamp_unix_secs)
                .then_with(|| right.report_id.cmp(&left.report_id))
                .then_with(|| right.path.cmp(&left.path))
        });
        if summaries.len() > max_retained {
            for evicted in summaries.drain(max_retained..) {
                let _ = std::fs::remove_file(&evicted.path);
            }
        }
        Ok(summaries)
    }
}
