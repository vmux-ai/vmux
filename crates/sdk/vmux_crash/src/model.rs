use std::backtrace::{Backtrace, BacktraceStatus};
use std::collections::VecDeque;
use std::panic::PanicHookInfo;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

pub const DEFAULT_MAX_RETAINED_REPORTS: usize = 16;
pub const DEFAULT_MAX_BREADCRUMBS: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrashConsent {
    #[default]
    Disabled,
    LocalOnly,
    OptInUpload,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrashReportFormat {
    #[default]
    Json,
    Ron,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashConfig {
    pub app_name: String,
    pub app_version: String,
    pub report_dir: PathBuf,
    pub max_retained_reports: usize,
    pub consent: CrashConsent,
}

impl Default for CrashConfig {
    fn default() -> Self {
        Self {
            app_name: String::new(),
            app_version: String::new(),
            report_dir: PathBuf::new(),
            max_retained_reports: DEFAULT_MAX_RETAINED_REPORTS,
            consent: CrashConsent::Disabled,
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashBreadcrumb {
    pub category: String,
    pub message: String,
    pub timestamp_unix_secs: u64,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct BreadcrumbRing {
    pub max_entries: usize,
    pub entries: VecDeque<CrashBreadcrumb>,
}

impl Default for BreadcrumbRing {
    fn default() -> Self {
        Self {
            max_entries: DEFAULT_MAX_BREADCRUMBS,
            entries: VecDeque::new(),
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashReport {
    pub report_id: String,
    pub app_name: String,
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub message: String,
    pub location: Option<String>,
    pub backtrace: Option<String>,
    pub breadcrumbs: Vec<CrashBreadcrumb>,
    pub timestamp_unix_secs: u64,
}

impl From<&PanicHookInfo<'_>> for CrashReport {
    fn from(info: &PanicHookInfo<'_>) -> Self {
        let message = if let Some(text) = info.payload().downcast_ref::<&str>() {
            (*text).to_string()
        } else if let Some(text) = info.payload().downcast_ref::<String>() {
            text.clone()
        } else {
            "panic payload unavailable".to_string()
        };
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()));
        let captured = Backtrace::capture();
        let backtrace = if captured.status() == BacktraceStatus::Captured {
            Some(captured.to_string())
        } else {
            None
        };
        Self {
            report_id: String::new(),
            app_name: String::new(),
            app_version: String::new(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            message,
            location,
            backtrace,
            breadcrumbs: Vec::new(),
            timestamp_unix_secs: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashReportSummary {
    pub report_id: String,
    pub path: PathBuf,
    pub app_name: String,
    pub app_version: String,
    pub message: String,
    pub timestamp_unix_secs: u64,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingCrashReports {
    pub reports: Vec<CrashReportSummary>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RecordBreadcrumbRequest {
    pub category: String,
    pub message: String,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanCrashReportsRequest;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrashReportsDiscovered {
    pub count: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct WriteCrashReportRequest {
    pub report: CrashReport,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CrashReportPersisted {
    pub report_id: String,
    pub path: PathBuf,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PurgeCrashReportsRequest;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CrashUploadRequested {
    pub report_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedCrashReport {
    pub format: CrashReportFormat,
    pub payload: String,
}

impl TryFrom<(&CrashReport, CrashReportFormat)> for EncodedCrashReport {
    type Error = String;

    fn try_from((report, format): (&CrashReport, CrashReportFormat)) -> Result<Self, Self::Error> {
        let payload = match format {
            CrashReportFormat::Json => {
                serde_json::to_string_pretty(report).map_err(|error| error.to_string())?
            }
            CrashReportFormat::Ron => {
                ron::ser::to_string_pretty(report, ron::ser::PrettyConfig::default())
                    .map_err(|error| error.to_string())?
            }
        };
        Ok(Self { format, payload })
    }
}

impl TryFrom<&EncodedCrashReport> for CrashReport {
    type Error = String;

    fn try_from(encoded: &EncodedCrashReport) -> Result<Self, Self::Error> {
        match encoded.format {
            CrashReportFormat::Json => {
                serde_json::from_str(&encoded.payload).map_err(|error| error.to_string())
            }
            CrashReportFormat::Ron => {
                ron::from_str(&encoded.payload).map_err(|error| error.to_string())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HomeScrubInput<'a> {
    pub text: &'a str,
    pub home_dir: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrubbedText(pub String);

impl From<HomeScrubInput<'_>> for ScrubbedText {
    fn from(input: HomeScrubInput<'_>) -> Self {
        let Some(raw_home) = input.home_dir else {
            return Self(input.text.to_string());
        };
        let home = raw_home.trim_end_matches(['/', '\\']);
        if home.is_empty() {
            return Self(input.text.to_string());
        }
        let mut parts = input.text.split(home);
        let Some(first) = parts.next() else {
            return Self(String::new());
        };
        let mut output = String::with_capacity(input.text.len());
        output.push_str(first);
        for part in parts {
            let is_boundary = match part.chars().next() {
                None => true,
                Some(ch) => {
                    matches!(
                        ch,
                        '/' | '\\' | ':' | '"' | '\'' | ')' | ']' | '}' | ',' | ';'
                    ) || ch.is_whitespace()
                }
            };
            if is_boundary {
                output.push('~');
            } else {
                output.push_str(home);
            }
            output.push_str(part);
        }
        Self(output)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrubbedCrashReport(pub CrashReport);

impl From<(CrashReport, Option<&str>)> for ScrubbedCrashReport {
    fn from((mut report, home_dir): (CrashReport, Option<&str>)) -> Self {
        report.message = ScrubbedText::from(HomeScrubInput {
            text: &report.message,
            home_dir,
        })
        .0;
        report.location = report.location.map(|location| {
            ScrubbedText::from(HomeScrubInput {
                text: &location,
                home_dir,
            })
            .0
        });
        report.backtrace = report.backtrace.map(|backtrace| {
            ScrubbedText::from(HomeScrubInput {
                text: &backtrace,
                home_dir,
            })
            .0
        });
        for breadcrumb in &mut report.breadcrumbs {
            breadcrumb.message = ScrubbedText::from(HomeScrubInput {
                text: &breadcrumb.message,
                home_dir,
            })
            .0;
        }
        Self(report)
    }
}
