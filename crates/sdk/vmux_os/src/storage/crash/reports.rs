use std::fs;

use vmux_path::{AtomicPublication, SecurePath, UserHome};

use super::retention::{RetainedReports, RetentionQuery};
use crate::crash::jobs::{
    PurgeReportsJob, PurgedReports, ScanReportsJob, ScannedReports, WriteReportJob, WrittenReport,
};
use crate::crash::model::{CrashReportFormat, EncodedCrashReport, ScrubbedCrashReport};

impl TryFrom<WriteReportJob> for WrittenReport {
    type Error = String;

    fn try_from(job: WriteReportJob) -> Result<Self, Self::Error> {
        let home_dir = UserHome::try_from(())
            .ok()
            .map(|home| home.as_path().to_string_lossy().into_owned());
        let scrubbed = ScrubbedCrashReport::from((job.report, home_dir.as_deref())).0;
        let encoded = EncodedCrashReport::try_from((&scrubbed, job.format))?;
        fs::create_dir_all(&job.report_dir).map_err(|error| error.to_string())?;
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
        let ext = match job.format {
            CrashReportFormat::Json => "json",
            CrashReportFormat::Ron => "ron",
        };
        let path = job.report_dir.join(format!("{safe_id}.{ext}"));
        AtomicPublication::from((
            path.as_ref(),
            encoded.payload.as_bytes(),
            SecurePath::PRIVATE_FILE_MODE,
        ))
        .result
        .map_err(|error| error.to_string())?;
        let retained_reports = RetainedReports::try_from(RetentionQuery {
            dir: &job.report_dir,
            max_retained: job.max_retained_reports,
        })?
        .0;
        Ok(Self {
            report_id: scrubbed.report_id,
            path,
            retained_reports,
        })
    }
}

impl TryFrom<ScanReportsJob> for ScannedReports {
    type Error = String;

    fn try_from(job: ScanReportsJob) -> Result<Self, Self::Error> {
        if !job.report_dir.exists() {
            return Ok(Self {
                reports: Vec::new(),
            });
        }
        let reports = RetainedReports::try_from(RetentionQuery {
            dir: &job.report_dir,
            max_retained: job.max_retained_reports,
        })?
        .0;
        Ok(Self { reports })
    }
}

impl TryFrom<PurgeReportsJob> for PurgedReports {
    type Error = String;

    fn try_from(job: PurgeReportsJob) -> Result<Self, Self::Error> {
        if !job.report_dir.exists() {
            return Ok(Self);
        }
        let entries = fs::read_dir(&job.report_dir).map_err(|error| error.to_string())?;
        for entry in entries.flatten() {
            let path = entry.path();
            if !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("json" | "ron")
            ) {
                continue;
            }
            if let Ok(meta) = fs::symlink_metadata(&path)
                && !meta.file_type().is_symlink()
                && meta.file_type().is_file()
            {
                let _ = fs::remove_file(&path);
            }
        }
        Ok(Self)
    }
}
