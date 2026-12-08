use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
    UNNotificationSound, UNUserNotificationCenter,
};
use vmux_ecs::notify::OsNotify;

pub(crate) struct NativeNotifier;

impl NativeNotifier {
    pub(crate) fn request_auth() {
        let Some(center) = Self::current_center() else {
            return;
        };
        let handler = RcBlock::new(|_granted: Bool, _error: *mut NSError| {});
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &handler,
        );
    }

    fn current_center() -> Option<Retained<UNUserNotificationCenter>> {
        NSBundle::mainBundle().bundleIdentifier()?;
        Some(UNUserNotificationCenter::currentNotificationCenter())
    }

    pub(crate) fn post(events: &[OsNotify], mut next_id: impl FnMut() -> String) {
        match Self::current_center() {
            Some(center) => {
                for ev in events {
                    let content = UNMutableNotificationContent::new();
                    content.setTitle(&NSString::from_str(&ev.title));
                    if !ev.body.is_empty() {
                        content.setBody(&NSString::from_str(&ev.body));
                    }
                    content.setSound(Some(&UNNotificationSound::defaultSound()));
                    let id = NSString::from_str(&next_id());
                    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
                        &id, &content, None,
                    );
                    center.addNotificationRequest_withCompletionHandler(&request, None);
                }
            }
            None => {
                for ev in events {
                    let _ = next_id();
                    Self::osascript_notify(&ev.title, &ev.body);
                }
            }
        }
    }

    fn osascript_notify(title: &str, body: &str) {
        let script = format!(
            "display notification \"{}\" with title \"{}\" sound name \"default\"",
            Self::escape(body),
            Self::escape(title)
        );
        if let Ok(mut child) = std::process::Command::new("osascript")
            .arg("-e")
            .arg(script)
            .spawn()
        {
            bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
                .spawn(async move {
                    let _ = child.wait();
                })
                .detach();
        }
    }

    fn escape(value: &str) -> String {
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace(['\r', '\n'], " ")
    }
}
