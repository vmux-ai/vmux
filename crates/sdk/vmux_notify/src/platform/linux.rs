use std::process::Command;

use super::NotifyPlatform;
use crate::dispatch::DeliverNotificationJob;
use crate::model::NotificationUrgency;

pub(crate) struct Platform;

impl NotifyPlatform for Platform {
    fn deliver(job: &DeliverNotificationJob) -> Result<(), String> {
        let urgency = match job.urgency {
            NotificationUrgency::Low => "low",
            NotificationUrgency::Normal => "normal",
            NotificationUrgency::Critical => "critical",
        };
        let body = match &job.subtitle {
            Some(subtitle) => format!("{subtitle}\n{}", job.body),
            None => job.body.clone(),
        };
        let mut command = Command::new("notify-send");
        command.arg("--urgency").arg(urgency);
        if job.silent {
            command.arg("--hint").arg("int:suppress-sound:1");
        }
        command.arg("--").arg(&job.title).arg(&body);
        let output = command
            .output()
            .map_err(|error| format!("failed to invoke notify-send: {error}"))?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if stderr.is_empty() {
                Err(format!("notify-send exited with status {}", output.status))
            } else {
                Err(format!("notify-send failed: {stderr}"))
            }
        }
    }
}
