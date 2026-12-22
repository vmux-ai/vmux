use std::path::PathBuf;

use bevy_ecs::prelude::Component;
use vmux_job::Job;
use vmux_path::{AtomicFile, BoundedFile};

use crate::model::{
    CrashReport, CrashReportFormat, CrashReportSummary, EncodedCrashReport, ScrubbedCrashReport,
};

const MAX_CRASH_REPORT_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Component)]
pub(crate) struct WriteReportOp;

#[derive(Component)]
pub(crate) struct ScanReportsOp;

#[derive(Component)]
pub(crate) struct PurgeReportsOp;

#[derive(Clone, Debug)]
pub(crate) struct WriteReportJob {
    pub(crate) report_dir: PathBuf,
    pub(crate) max_retained_reports: usize,
    pub(crate) format: CrashReportFormat,
    pub(crate) report: CrashReport,
}

#[derive(Clone, Debug)]
pub(crate) struct WrittenReport {
    pub(crate) report_id: String,
    pub(crate) path: PathBuf,
    pub(crate) retained_reports: Vec<CrashReportSummary>,
}

impl Job for WriteReportJob {
    type Output = Result<WrittenReport, String>;

    fn run(self) -> Self::Output {
        let home_dir = std::env::var("HOME")
            .ok()
            .filter(|value| !value.is_empty())
            .or_else(|| {
                std::env::var("USERPROFILE")
                    .ok()
                    .filter(|value| !value.is_empty())
            });
        let scrubbed = ScrubbedCrashReport::from((self.report, home_dir.as_deref())).0;
        let encoded = EncodedCrashReport::try_from((&scrubbed, self.format))?;
        std::fs::create_dir_all(&self.report_dir).map_err(|error| error.to_string())?;
        let mut safe_id = String::with_capacity(scrubbed.report_id.len());
        for ch in scrubbed.report_id.chars() {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                safe_id.push(ch);
            } else {
                safe_id.push('_');
            }
        }
        if safe_id.is_empty() {
            safe_id.push_str("crash");
        }
        let ext = match self.format {
            CrashReportFormat::Json => "json",
            CrashReportFormat::Ron => "ron",
        };
        let filename = format!("{safe_id}.{ext}");
        let path = self.report_dir.join(filename);
        AtomicFile::write_private(&path, encoded.payload.as_bytes())
            .map_err(|error| error.to_string())?;
        let scanned = ScanReportsJob {
            report_dir: self.report_dir,
            max_retained_reports: self.max_retained_reports,
        }
        .run()?;
        Ok(WrittenReport {
            report_id: scrubbed.report_id,
            path,
            retained_reports: scanned.reports,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ScanReportsJob {
    pub(crate) report_dir: PathBuf,
    pub(crate) max_retained_reports: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct ScannedReports {
    pub(crate) reports: Vec<CrashReportSummary>,
}

impl Job for ScanReportsJob {
    type Output = Result<ScannedReports, String>;

    fn run(self) -> Self::Output {
        if !self.report_dir.exists() {
            return Ok(ScannedReports {
                reports: Vec::new(),
            });
        }
        let entries = std::fs::read_dir(&self.report_dir).map_err(|error| error.to_string())?;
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
            let encoded = EncodedCrashReport { format, payload };
            let Ok(report) = CrashReport::try_from(&encoded) else {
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
        if summaries.len() > self.max_retained_reports {
            for evicted in summaries.drain(self.max_retained_reports..) {
                let _ = std::fs::remove_file(&evicted.path);
            }
        }
        Ok(ScannedReports { reports: summaries })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PurgeReportsJob {
    pub(crate) report_dir: PathBuf,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PurgedReports;

impl Job for PurgeReportsJob {
    type Output = Result<PurgedReports, String>;

    fn run(self) -> Self::Output {
        if !self.report_dir.exists() {
            return Ok(PurgedReports);
        }
        let entries = std::fs::read_dir(&self.report_dir).map_err(|error| error.to_string())?;
        for entry in entries.flatten() {
            let path = entry.path();
            let is_report = matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("json" | "ron")
            );
            if !is_report {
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
