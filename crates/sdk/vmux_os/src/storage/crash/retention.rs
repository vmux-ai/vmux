use std::fs;
use std::path::Path;

use vmux_path::BoundedRegular;

use crate::crash::model::{CrashReport, CrashReportFormat, CrashReportSummary, EncodedCrashReport};

const MAX_CRASH_REPORT_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) struct RetentionQuery<'a> {
    pub(super) dir: &'a Path,
    pub(super) max_retained: usize,
}

pub(super) struct RetainedReports(pub(super) Vec<CrashReportSummary>);

impl TryFrom<RetentionQuery<'_>> for RetainedReports {
    type Error = String;

    fn try_from(query: RetentionQuery<'_>) -> Result<Self, Self::Error> {
        let entries = fs::read_dir(query.dir).map_err(|error| error.to_string())?;
        let mut summaries = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let format = match path.extension().and_then(|ext| ext.to_str()) {
                Some("json") => CrashReportFormat::Json,
                Some("ron") => CrashReportFormat::Ron,
                _ => continue,
            };
            let Ok(payload) =
                String::try_from(BoundedRegular(path.as_ref(), MAX_CRASH_REPORT_BYTES))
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
        if summaries.len() > query.max_retained {
            for evicted in summaries.drain(query.max_retained..) {
                let _ = fs::remove_file(&evicted.path);
            }
        }
        Ok(Self(summaries))
    }
}
