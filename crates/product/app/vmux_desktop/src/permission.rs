use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use bevy_cef::prelude::{MediaPermissionReceiver, resolve_media_permission};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use vmux_layout::settings::ResolvedLocale;
use vmux_ui::i18n::{Locale, TranslationValue};

#[cfg(target_os = "macos")]
use objc2::MainThreadMarker;
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSImage};
#[cfg(target_os = "macos")]
use objc2_foundation::NSString;

pub struct PermissionsPlugin;

impl Plugin for PermissionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_media_store).add_systems(
            Update,
            (drain_media_requests, persist_media_permissions).chain(),
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PermissionDecision {
    Allow,
    Block,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginPermissions {
    #[serde(default)]
    pub camera: Option<PermissionDecision>,
    #[serde(default)]
    pub microphone: Option<PermissionDecision>,
    #[serde(default)]
    pub screen: Option<PermissionDecision>,
}

#[derive(Component, Clone, Debug, Default, Serialize, Deserialize)]
pub struct MediaPermissionStore {
    #[serde(default)]
    origins: HashMap<String, OriginPermissions>,
}

#[derive(Component)]
struct MediaPermissionDirty;

fn spawn_media_store(mut commands: Commands) {
    let store: MediaPermissionStore =
        crate::driver::MediaPermissionIo::read(&MediaPermissionPolicy::path())
            .ok()
            .and_then(|text| ron::from_str(&text).ok())
            .unwrap_or_default();
    commands.spawn((Name::new("Media permissions"), store));
}

struct MediaPermissionPolicy<'a>(&'a mut MediaPermissionStore);

impl MediaPermissionPolicy<'_> {
    fn path() -> PathBuf {
        vmux_ecs::profile::ProfilePaths::current()
            .profile()
            .join("media_permissions.ron")
    }

    fn decision_for(&self, origin: &str, categories: RequestCategories) -> Resolution {
        let entry = self.0.origins.get(origin);
        let checks = [
            (categories.camera, entry.and_then(|e| e.camera)),
            (categories.microphone, entry.and_then(|e| e.microphone)),
            (categories.screen, entry.and_then(|e| e.screen)),
        ];
        if checks
            .iter()
            .any(|(requested, stored)| *requested && *stored == Some(PermissionDecision::Block))
        {
            Resolution::Deny
        } else if checks
            .iter()
            .any(|(requested, stored)| *requested && stored.is_none())
        {
            Resolution::Prompt
        } else {
            Resolution::Grant
        }
    }

    fn record(&mut self, origin: &str, categories: RequestCategories, allow: bool) {
        let decision = if allow {
            PermissionDecision::Allow
        } else {
            PermissionDecision::Block
        };
        let entry = self.0.origins.entry(origin.to_string()).or_default();
        if categories.camera {
            entry.camera = Some(decision);
        }
        if categories.microphone {
            entry.microphone = Some(decision);
        }
        if categories.screen {
            entry.screen = Some(decision);
        }
    }
}

#[derive(Clone, Copy)]
struct RequestCategories {
    camera: bool,
    microphone: bool,
    screen: bool,
}

impl RequestCategories {
    fn host_allowed(&self) -> bool {
        (!self.camera || vmux_profile::Product::camera())
            && (!self.microphone || vmux_profile::Product::microphone())
            && (!self.screen || vmux_profile::Product::screen())
    }

    fn host(origin: &str) -> &str {
        let without_scheme = origin
            .split_once("://")
            .map(|(_, rest)| rest)
            .unwrap_or(origin);
        without_scheme.split('/').next().unwrap_or(without_scheme)
    }

    fn phrase(&self, locale: &Locale) -> String {
        let kind =
            i64::from(self.camera) + 2 * i64::from(self.microphone) + 4 * i64::from(self.screen);
        locale.translate_with(
            "media-permission-devices",
            &[("kind", TranslationValue::Number(kind))],
        )
    }

    fn prompt_copy(&self, origin: &str, locale: &Locale) -> (String, String) {
        let devices = self.phrase(locale);
        let title = locale.translate_with(
            "media-permission-title",
            &[
                ("host", TranslationValue::String(Self::host(origin))),
                ("devices", TranslationValue::String(&devices)),
            ],
        );
        let description = locale.translate_with(
            "media-permission-remember",
            &[(
                "product",
                TranslationValue::String(vmux_profile::Product::name()),
            )],
        );
        (title, description)
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn symbol(&self) -> &'static str {
        if self.camera {
            "video.fill"
        } else if self.microphone {
            "mic.fill"
        } else {
            "rectangle.on.rectangle"
        }
    }

    #[cfg(target_os = "macos")]
    fn prompt_native(self, origin: &str, locale: &Locale) -> Option<bool> {
        let mtm = MainThreadMarker::new()?;
        let (title, description) = self.prompt_copy(origin, locale);
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(&title));
        alert.setInformativeText(&NSString::from_str(&description));
        if let Some(icon) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(self.symbol()),
            None,
        ) {
            unsafe { alert.setIcon(Some(&icon)) };
        }
        alert.addButtonWithTitle(&NSString::from_str(
            &locale.translate("media-permission-allow"),
        ));
        alert.addButtonWithTitle(&NSString::from_str(
            &locale.translate("media-permission-block"),
        ));
        Some(alert.runModal() == NSAlertFirstButtonReturn)
    }

    #[cfg(not(target_os = "macos"))]
    fn prompt_native(self, origin: &str, locale: &Locale) -> Option<bool> {
        let (title, description) = self.prompt_copy(origin, locale);
        let request = vmux_window::dialog::MessageDialogRequest::new(title, description)
            .level(vmux_window::dialog::DialogLevel::Info)
            .buttons(vmux_window::dialog::DialogButtons::YesNo);
        Some(vmux_window::dialog::NativeDialog::show_message_blocking(
            request,
        ))
    }
}

enum Resolution {
    Grant,
    Deny,
    Prompt,
}

fn drain_media_requests(
    receiver: Res<MediaPermissionReceiver>,
    mut store: Single<(Entity, &mut MediaPermissionStore)>,
    mut commands: Commands,
    _main_thread: NonSendMarker,
    locale: Res<ResolvedLocale>,
) {
    let (entity, store) = &mut *store;
    let mut policy = MediaPermissionPolicy(store);
    while let Ok(request) = receiver.0.try_recv() {
        let categories = RequestCategories {
            camera: request.wants_camera,
            microphone: request.wants_microphone,
            screen: request.wants_screen,
        };
        let resolution = if categories.host_allowed() {
            policy.decision_for(&request.origin, categories)
        } else {
            Resolution::Deny
        };
        let allow = match resolution {
            Resolution::Grant => true,
            Resolution::Deny => false,
            Resolution::Prompt => match categories.prompt_native(&request.origin, &locale.0) {
                Some(decision) => {
                    policy.record(&request.origin, categories, decision);
                    commands.entity(*entity).insert(MediaPermissionDirty);
                    decision
                }
                None => false,
            },
        };
        resolve_media_permission(request.request_id, allow);
    }
}

fn persist_media_permissions(
    stores: Query<(Entity, &MediaPermissionStore), With<MediaPermissionDirty>>,
    mut commands: Commands,
) {
    for (entity, store) in &stores {
        commands.entity(entity).remove::<MediaPermissionDirty>();
        let path = MediaPermissionPolicy::path();
        let Ok(text) = ron::ser::to_string_pretty(store, ron::ser::PrettyConfig::default()) else {
            continue;
        };
        if let Err(error) = crate::driver::MediaPermissionIo::write(&path, text.as_bytes()) {
            warn!(
                "failed to persist media permissions to {}: {error}",
                path.display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl RequestCategories {
        fn new(camera: bool, microphone: bool, screen: bool) -> Self {
            Self {
                camera,
                microphone,
                screen,
            }
        }
    }

    struct PermissionFixture;

    impl PermissionFixture {
        fn with_origin(origin: &str, perms: OriginPermissions) -> MediaPermissionStore {
            let mut store = MediaPermissionStore::default();
            store.origins.insert(origin.to_string(), perms);
            store
        }
    }

    #[test]
    fn unknown_origin_prompts() {
        let mut store = MediaPermissionStore::default();
        assert!(matches!(
            MediaPermissionPolicy(&mut store).decision_for(
                "https://meet.google.com",
                RequestCategories::new(false, true, false)
            ),
            Resolution::Prompt
        ));
    }

    #[test]
    fn all_requested_categories_allowed_grants() {
        let mut store = PermissionFixture::with_origin(
            "https://meet.google.com",
            OriginPermissions {
                camera: Some(PermissionDecision::Allow),
                microphone: Some(PermissionDecision::Allow),
                screen: None,
            },
        );
        assert!(matches!(
            MediaPermissionPolicy(&mut store).decision_for(
                "https://meet.google.com",
                RequestCategories::new(true, true, false)
            ),
            Resolution::Grant
        ));
    }

    #[test]
    fn any_blocked_requested_category_denies() {
        let mut store = PermissionFixture::with_origin(
            "https://meet.google.com",
            OriginPermissions {
                camera: Some(PermissionDecision::Allow),
                microphone: Some(PermissionDecision::Block),
                screen: None,
            },
        );
        assert!(matches!(
            MediaPermissionPolicy(&mut store).decision_for(
                "https://meet.google.com",
                RequestCategories::new(true, true, false)
            ),
            Resolution::Deny
        ));
    }

    #[test]
    fn blocked_category_denies_even_when_paired_with_unset_category() {
        let mut store = PermissionFixture::with_origin(
            "https://meet.google.com",
            OriginPermissions {
                camera: None,
                microphone: Some(PermissionDecision::Block),
                screen: None,
            },
        );
        assert!(matches!(
            MediaPermissionPolicy(&mut store).decision_for(
                "https://meet.google.com",
                RequestCategories::new(true, true, false)
            ),
            Resolution::Deny
        ));
    }

    #[test]
    fn stored_decision_for_other_category_still_prompts() {
        let mut store = PermissionFixture::with_origin(
            "https://meet.google.com",
            OriginPermissions {
                camera: Some(PermissionDecision::Allow),
                microphone: None,
                screen: None,
            },
        );
        assert!(matches!(
            MediaPermissionPolicy(&mut store).decision_for(
                "https://meet.google.com",
                RequestCategories::new(true, true, false)
            ),
            Resolution::Prompt
        ));
    }

    #[test]
    fn record_sets_only_requested_categories() {
        let mut store = MediaPermissionStore::default();
        MediaPermissionPolicy(&mut store).record(
            "https://meet.google.com",
            RequestCategories::new(true, true, false),
            true,
        );
        let entry = store.origins.get("https://meet.google.com").unwrap();
        assert_eq!(entry.camera, Some(PermissionDecision::Allow));
        assert_eq!(entry.microphone, Some(PermissionDecision::Allow));
        assert_eq!(entry.screen, None);
    }

    #[test]
    fn permission_host_strips_scheme_and_path() {
        assert_eq!(
            RequestCategories::host("https://meet.google.com/abc"),
            "meet.google.com"
        );
        assert_eq!(
            RequestCategories::host("meet.google.com"),
            "meet.google.com"
        );
    }

    #[test]
    fn prompt_copy_formats_localized_title_and_description() {
        let locale = Locale::from("en-US");
        let (title, description) = RequestCategories::new(true, true, false)
            .prompt_copy("https://meet.google.com/abc", &locale);
        assert!(title.contains("meet.google.com"), "{title}");
        assert!(!description.is_empty());
    }
}
