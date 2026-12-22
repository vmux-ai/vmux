use std::process::Command;

use super::NotifyPlatform;
use crate::dispatch::DeliverNotificationJob;
use crate::model::NotificationUrgency;

pub(crate) struct Platform;

impl NotifyPlatform for Platform {
    fn deliver(job: &DeliverNotificationJob) -> Result<(), String> {
        let statement = match (&job.subtitle, job.silent, job.urgency) {
            (Some(_), true, _) => {
                "display notification (item 1 of argv) with title (item 2 of argv) subtitle (item 3 of argv)"
            }
            (Some(_), false, NotificationUrgency::Critical) => {
                "display notification (item 1 of argv) with title (item 2 of argv) subtitle (item 3 of argv) sound name \"Basso\""
            }
            (Some(_), false, NotificationUrgency::Low | NotificationUrgency::Normal) => {
                "display notification (item 1 of argv) with title (item 2 of argv) subtitle (item 3 of argv) sound name \"default\""
            }
            (None, true, _) => "display notification (item 1 of argv) with title (item 2 of argv)",
            (None, false, NotificationUrgency::Critical) => {
                "display notification (item 1 of argv) with title (item 2 of argv) sound name \"Basso\""
            }
            (None, false, NotificationUrgency::Low | NotificationUrgency::Normal) => {
                "display notification (item 1 of argv) with title (item 2 of argv) sound name \"default\""
            }
        };
        let mut command = Command::new("osascript");
        command
            .arg("-e")
            .arg("on run argv")
            .arg("-e")
            .arg(statement)
            .arg("-e")
            .arg("end run")
            .arg("--")
            .arg(&job.body)
            .arg(&job.title);
        if let Some(subtitle) = &job.subtitle {
            command.arg(subtitle);
        }
        let output = command
            .output()
            .map_err(|error| format!("failed to invoke osascript: {error}"))?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if stderr.is_empty() {
                Err(format!("osascript exited with status {}", output.status))
            } else {
                Err(format!("osascript failed: {stderr}"))
            }
        }
    }
}
