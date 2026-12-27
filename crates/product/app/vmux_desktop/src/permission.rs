use std::collections::HashMap;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use serde::{Deserialize, Serialize};
use vmux_cef::prelude::{
    MediaPermissionReceiver, PendingMediaPermissions, resolve_media_permission_in,
};
use vmux_command::ResolvedLocale;
use vmux_i18n::{Locale, TranslationValue};
use vmux_store::{DocumentFormat, DocumentPlugin, DocumentStoreConfig};

use crate::platform::{MediaPermissionPromptOutcome, MediaPermissionPromptRequest};

const MAX_MEDIA_PERMISSION_BYTES: u64 = 1024 * 1024;

pub struct PermissionsPlugin;

impl Plugin for PermissionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DocumentPlugin::<MediaPermissionStore>::new(
            DocumentStoreConfig {
                path: Some(
                    vmux_profile::ProfilePaths::current()
                        .profile()
                        .join("media_permissions.ron"),
                ),
                format: DocumentFormat::Ron,
                pretty: true,
                trailing_newline: false,
                debounce: Duration::from_millis(250),
                max_bytes: MAX_MEDIA_PERMISSION_BYTES,
                recover_corrupt: true,
                ..Default::default()
            },
        ))
        .add_systems(Update, drain_media_requests);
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

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaPermissionStore {
    #[serde(default)]
    origins: HashMap<String, OriginPermissions>,
}

struct OriginPolicy<'a> {
    origin: &'a str,
    categories: RequestCategories,
}

impl OriginPolicy<'_> {
    fn decision(&self, origins: &HashMap<String, OriginPermissions>) -> Resolution {
        let entry = origins.get(self.origin);
        let checks = [
            (self.categories.camera, entry.and_then(|e| e.camera)),
            (self.categories.microphone, entry.and_then(|e| e.microphone)),
            (self.categories.screen, entry.and_then(|e| e.screen)),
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

    fn record(&self, origins: &mut HashMap<String, OriginPermissions>, allow: bool) {
        let decision = if allow {
            PermissionDecision::Allow
        } else {
            PermissionDecision::Block
        };
        let entry = origins.entry(self.origin.to_string()).or_default();
        if self.categories.camera {
            entry.camera = Some(decision);
        }
        if self.categories.microphone {
            entry.microphone = Some(decision);
        }
        if self.categories.screen {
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

    fn symbol(&self) -> &'static str {
        if self.camera {
            "video.fill"
        } else if self.microphone {
            "mic.fill"
        } else {
            "rectangle.on.rectangle"
        }
    }

    fn prompt_native(self, origin: &str, locale: &Locale) -> Option<bool> {
        let (title, description) = self.prompt_copy(origin, locale);
        let allow_label = locale.translate("media-permission-allow");
        let block_label = locale.translate("media-permission-block");
        MediaPermissionPromptOutcome::from(MediaPermissionPromptRequest {
            title: &title,
            description: &description,
            allow_label: &allow_label,
            block_label: &block_label,
            symbol: self.symbol(),
        })
        .0
    }
}

enum Resolution {
    Grant,
    Deny,
    Prompt,
}

fn drain_media_requests(
    receiver: Res<MediaPermissionReceiver>,
    permissions: Option<NonSend<PendingMediaPermissions>>,
    mut stores: Query<&mut MediaPermissionStore>,
    _main_thread: NonSendMarker,
    locales: Query<&ResolvedLocale>,
) {
    let Ok(mut store) = stores.single_mut() else {
        return;
    };
    let fallback_locale = ResolvedLocale::default();
    let locale = locales.iter().next().unwrap_or(&fallback_locale);
    let Some(permissions) = permissions else {
        return;
    };
    while let Some(request) = receiver.0.try_recv() {
        let categories = RequestCategories {
            camera: request.wants_camera,
            microphone: request.wants_microphone,
            screen: request.wants_screen,
        };
        let policy = OriginPolicy {
            origin: &request.origin,
            categories,
        };
        let resolution = if categories.host_allowed() {
            policy.decision(&store.origins)
        } else {
            Resolution::Deny
        };
        let allow = match resolution {
            Resolution::Grant => true,
            Resolution::Deny => false,
            Resolution::Prompt => match categories.prompt_native(&request.origin, &locale.0) {
                Some(decision) => {
                    policy.record(&mut store.origins, decision);
                    decision
                }
                None => false,
            },
        };
        resolve_media_permission_in(&permissions, request.request_id, allow);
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
        fn world(store: MediaPermissionStore) -> World {
            let mut world = World::new();
            world.spawn(store);
            world
        }

        fn with_origin(origin: &str, perms: OriginPermissions) -> World {
            let mut store = MediaPermissionStore::default();
            store.origins.insert(origin.to_string(), perms);
            Self::world(store)
        }

        fn decision(world: &mut World, origin: &str, categories: RequestCategories) -> Resolution {
            let store = world
                .query::<&MediaPermissionStore>()
                .single(world)
                .unwrap();
            OriginPolicy { origin, categories }.decision(&store.origins)
        }
    }

    #[test]
    fn unknown_origin_prompts() {
        let mut world = PermissionFixture::world(MediaPermissionStore::default());
        assert!(matches!(
            PermissionFixture::decision(
                &mut world,
                "https://meet.google.com",
                RequestCategories::new(false, true, false)
            ),
            Resolution::Prompt
        ));
    }

    #[test]
    fn all_requested_categories_allowed_grants() {
        let mut world = PermissionFixture::with_origin(
            "https://meet.google.com",
            OriginPermissions {
                camera: Some(PermissionDecision::Allow),
                microphone: Some(PermissionDecision::Allow),
                screen: None,
            },
        );
        assert!(matches!(
            PermissionFixture::decision(
                &mut world,
                "https://meet.google.com",
                RequestCategories::new(true, true, false)
            ),
            Resolution::Grant
        ));
    }

    #[test]
    fn any_blocked_requested_category_denies() {
        let mut world = PermissionFixture::with_origin(
            "https://meet.google.com",
            OriginPermissions {
                camera: Some(PermissionDecision::Allow),
                microphone: Some(PermissionDecision::Block),
                screen: None,
            },
        );
        assert!(matches!(
            PermissionFixture::decision(
                &mut world,
                "https://meet.google.com",
                RequestCategories::new(true, true, false)
            ),
            Resolution::Deny
        ));
    }

    #[test]
    fn blocked_category_denies_even_when_paired_with_unset_category() {
        let mut world = PermissionFixture::with_origin(
            "https://meet.google.com",
            OriginPermissions {
                camera: None,
                microphone: Some(PermissionDecision::Block),
                screen: None,
            },
        );
        assert!(matches!(
            PermissionFixture::decision(
                &mut world,
                "https://meet.google.com",
                RequestCategories::new(true, true, false)
            ),
            Resolution::Deny
        ));
    }

    #[test]
    fn stored_decision_for_other_category_still_prompts() {
        let mut world = PermissionFixture::with_origin(
            "https://meet.google.com",
            OriginPermissions {
                camera: Some(PermissionDecision::Allow),
                microphone: None,
                screen: None,
            },
        );
        assert!(matches!(
            PermissionFixture::decision(
                &mut world,
                "https://meet.google.com",
                RequestCategories::new(true, true, false)
            ),
            Resolution::Prompt
        ));
    }

    #[test]
    fn record_sets_only_requested_categories() {
        let mut world = PermissionFixture::world(MediaPermissionStore::default());
        {
            let mut store = world
                .query::<&mut MediaPermissionStore>()
                .single_mut(&mut world)
                .unwrap();
            OriginPolicy {
                origin: "https://meet.google.com",
                categories: RequestCategories::new(true, true, false),
            }
            .record(&mut store.origins, true);
        }
        let store = world
            .query::<&MediaPermissionStore>()
            .single(&world)
            .unwrap();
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
