use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use serde::{Deserialize, Serialize};
use vmux_cef::prelude::{
    MediaPermissionReceiver, PendingMediaPermissions, resolve_media_permission_in,
};
use vmux_command::ResolvedLocale;
use vmux_i18n::{FormattedText, Locale, LocalizedText, TranslationValue};
use vmux_store::{DocumentFormat, DocumentPlugin, DocumentStoreConfig};

use crate::platform::{MediaPermissionPromptOutcome, MediaPermissionPromptRequest};

const MAX_MEDIA_PERMISSION_BYTES: u64 = 1024 * 1024;

pub struct PermissionsPlugin;

impl Plugin for PermissionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DocumentPlugin::<MediaPermissionStore>::new(
            DocumentStoreConfig {
                path: Some(
                    PathBuf::from(vmux_profile::StateDirectory(&vmux_profile::Paths::from(())))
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

#[derive(Clone, Copy)]
struct OriginPolicy<'a> {
    origin: &'a str,
    categories: RequestCategories,
    locale: &'a Locale,
}

impl<'a> From<OriginPolicy<'a>> for &'a str {
    fn from(policy: OriginPolicy<'a>) -> Self {
        let without_scheme = policy
            .origin
            .split_once("://")
            .map(|(_, rest)| rest)
            .unwrap_or(policy.origin);
        without_scheme.split('/').next().unwrap_or(without_scheme)
    }
}

impl From<OriginPolicy<'_>> for (String, String) {
    fn from(policy: OriginPolicy<'_>) -> Self {
        let kind = i64::from(policy.categories.camera)
            + 2 * i64::from(policy.categories.microphone)
            + 4 * i64::from(policy.categories.screen);
        let devices = String::from(FormattedText(
            policy.locale,
            "media-permission-devices",
            &[("kind", TranslationValue::Number(kind))],
        ));
        let title = String::from(FormattedText(
            policy.locale,
            "media-permission-title",
            &[
                ("host", TranslationValue::String(<&str>::from(policy))),
                ("devices", TranslationValue::String(&devices)),
            ],
        ));
        let description = String::from(FormattedText(
            policy.locale,
            "media-permission-remember",
            &[(
                "product",
                TranslationValue::String(vmux_profile::Product::NAME),
            )],
        ));
        (title, description)
    }
}

impl From<(OriginPolicy<'_>, &HashMap<String, OriginPermissions>)> for Resolution {
    fn from((policy, origins): (OriginPolicy<'_>, &HashMap<String, OriginPermissions>)) -> Self {
        let entry = origins.get(policy.origin);
        let checks = [
            (policy.categories.camera, entry.and_then(|e| e.camera)),
            (
                policy.categories.microphone,
                entry.and_then(|e| e.microphone),
            ),
            (policy.categories.screen, entry.and_then(|e| e.screen)),
        ];
        if checks
            .iter()
            .any(|(requested, stored)| *requested && *stored == Some(PermissionDecision::Block))
        {
            Self::Deny
        } else if checks
            .iter()
            .any(|(requested, stored)| *requested && stored.is_none())
        {
            Self::Prompt
        } else {
            Self::Grant
        }
    }
}

impl From<(Option<&OriginPermissions>, RequestCategories, bool)> for OriginPermissions {
    fn from(
        (existing, categories, allow): (Option<&OriginPermissions>, RequestCategories, bool),
    ) -> Self {
        let decision = if allow {
            PermissionDecision::Allow
        } else {
            PermissionDecision::Block
        };
        let mut entry = existing.cloned().unwrap_or_default();
        if categories.camera {
            entry.camera = Some(decision);
        }
        if categories.microphone {
            entry.microphone = Some(decision);
        }
        if categories.screen {
            entry.screen = Some(decision);
        }
        entry
    }
}

#[derive(Clone, Copy)]
struct RequestCategories {
    camera: bool,
    microphone: bool,
    screen: bool,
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
            locale: &locale.0,
        };
        let host_allowed = (!categories.camera || vmux_profile::Product::CAMERA)
            && (!categories.microphone || vmux_profile::Product::MICROPHONE)
            && (!categories.screen || vmux_profile::Product::SCREEN);
        let resolution = if host_allowed {
            Resolution::from((policy, &store.origins))
        } else {
            Resolution::Deny
        };
        let allow = match resolution {
            Resolution::Grant => true,
            Resolution::Deny => false,
            Resolution::Prompt => {
                let (title, description) = <(String, String)>::from(policy);
                let allow_label = String::from(LocalizedText(&locale.0, "media-permission-allow"));
                let block_label = String::from(LocalizedText(&locale.0, "media-permission-block"));
                let symbol = if categories.camera {
                    "video.fill"
                } else if categories.microphone {
                    "mic.fill"
                } else {
                    "rectangle.on.rectangle"
                };
                match MediaPermissionPromptOutcome::from(MediaPermissionPromptRequest {
                    title: &title,
                    description: &description,
                    allow_label: &allow_label,
                    block_label: &block_label,
                    symbol,
                })
                .0
                {
                    Some(decision) => {
                        let updated = OriginPermissions::from((
                            store.origins.get(&request.origin),
                            categories,
                            decision,
                        ));
                        store.origins.insert(request.origin.clone(), updated);
                        decision
                    }
                    None => false,
                }
            }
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
            let locale = Locale::from("en-US");
            Resolution::from((
                OriginPolicy {
                    origin,
                    categories,
                    locale: &locale,
                },
                &store.origins,
            ))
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
            let updated = OriginPermissions::from((
                store.origins.get("https://meet.google.com"),
                RequestCategories::new(true, true, false),
                true,
            ));
            store
                .origins
                .insert("https://meet.google.com".to_string(), updated);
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
        let locale = Locale::from("en-US");
        assert_eq!(
            <&str>::from(OriginPolicy {
                origin: "https://meet.google.com/abc",
                categories: RequestCategories::new(false, false, false),
                locale: &locale,
            }),
            "meet.google.com"
        );
        assert_eq!(
            <&str>::from(OriginPolicy {
                origin: "meet.google.com",
                categories: RequestCategories::new(false, false, false),
                locale: &locale,
            }),
            "meet.google.com"
        );
    }

    #[test]
    fn prompt_copy_formats_localized_title_and_description() {
        let locale = Locale::from("en-US");
        let (title, description) = <(String, String)>::from(OriginPolicy {
            origin: "https://meet.google.com/abc",
            categories: RequestCategories::new(true, true, false),
            locale: &locale,
        });
        assert!(title.contains("meet.google.com"), "{title}");
        assert!(!description.is_empty());
    }
}
