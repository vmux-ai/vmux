use super::NotifyPlatform;
use crate::dispatch::DeliverNotificationJob;

pub(crate) struct Platform;

impl NotifyPlatform for Platform {
    fn deliver(job: &DeliverNotificationJob) -> Result<(), String> {
        let _ = (
            &job.title,
            &job.body,
            &job.subtitle,
            job.urgency,
            job.silent,
        );
        Err("native desktop notifications are not supported on this platform".to_string())
    }
}
