use std::any::TypeId;
use std::any::type_name;
use std::fs;
use std::marker::PhantomData;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::OnceLock;

use super::*;
use crate::BindingPlugin;
use crate::manifest::{
    FeatureDeclaration, FeatureManifestOwner, ManifestPlugin, RegisteredManifest,
};

struct Feature;
struct Conflict;
struct MissingBinding;
struct UnpermittedPage;

impl Feature {
    const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
        source: r#"(
            commands: [(id: "example.open", aliases: ["open"], label: "Open", group: "File")],
        )"#,
        cache: || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        },
        cli_commands: &[],
        marker: PhantomData,
    };
}

impl Conflict {
    const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
        source: r#"(
            commands: [(id: "open", label: "Open", group: "File")],
        )"#,
        cache: || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        },
        cli_commands: &[],
        marker: PhantomData,
    };
}

impl MissingBinding {
    const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
        source: r#"(commands: [(id: "present", label: "Present", group: "File")])"#,
        cache: || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        },
        cli_commands: &[],
        marker: PhantomData,
    };
}

impl UnpermittedPage {
    const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
        source: r#"(pages: [(
            url: "vmux://restricted/", title: "Restricted", permissions: ["Allowed"],
        )])"#,
        cache: || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        },
        cli_commands: &[],
        marker: PhantomData,
    };
}

const OPEN_COMMAND_BINDING: crate::CommandBindingRegistration = crate::CommandBindingRegistration {
    owner: || FeatureId(TypeId::of::<Feature>()),
    source: Feature::MANIFEST.source,
    cache: Feature::MANIFEST.cache,
    selector: Some("example.open"),
};

#[test]
#[should_panic(expected = "does not permit subscribed UI state Denied")]
fn registry_finish_refuses_page_subscriptions_before_the_host_runs() {
    let mut app = App::new();
    app.add_plugins((
        RegistryPlugin,
        ManifestPlugin::new(UnpermittedPage::MANIFEST),
        BindingPlugin::page(crate::PageBindingRegistration {
            owner: || FeatureId(TypeId::of::<UnpermittedPage>()),
            source: UnpermittedPage::MANIFEST.source,
            cache: UnpermittedPage::MANIFEST.cache,
            type_name: type_name::<UnpermittedPage>,
            selector: None,
            states: &["Denied"],
        }),
    ));
    app.finish();
}

#[test]
#[should_panic(expected = "feature must declare command absent exactly once")]
fn registry_finish_refuses_an_owned_command_selector_missing_from_its_declaration() {
    let mut app = App::new();
    app.add_plugins((
        RegistryPlugin,
        ManifestPlugin::new(MissingBinding::MANIFEST),
        BindingPlugin::command(crate::CommandBindingRegistration {
            owner: || FeatureId(TypeId::of::<MissingBinding>()),
            source: MissingBinding::MANIFEST.source,
            cache: MissingBinding::MANIFEST.cache,
            selector: Some("absent"),
        }),
    ));
    app.finish();
}

#[test]
fn bindings_are_app_scoped_and_deduplicated() {
    let mut isolated = App::new();
    isolated.add_plugins((
        RegistryPlugin,
        ManifestPlugin::new(UnpermittedPage::MANIFEST),
    ));
    isolated.finish();
    assert!(
        RegisteredManifest::from((
            UnpermittedPage::MANIFEST,
            isolated
                .world_mut()
                .query::<&Registry>()
                .single(isolated.world())
                .unwrap()
        ))
        .0
        .is_some()
    );

    let mut app = App::new();
    let page = crate::PageBindingRegistration {
        owner: || FeatureId(TypeId::of::<UnpermittedPage>()),
        source: UnpermittedPage::MANIFEST.source,
        cache: UnpermittedPage::MANIFEST.cache,
        type_name: type_name::<UnpermittedPage>,
        selector: None,
        states: &["Allowed"],
    };
    app.add_plugins((
        RegistryPlugin,
        ManifestPlugin::new(Feature::MANIFEST),
        ManifestPlugin::new(UnpermittedPage::MANIFEST),
        BindingPlugin::pages(&[page, page]),
        BindingPlugin::command(OPEN_COMMAND_BINDING),
        BindingPlugin::command(OPEN_COMMAND_BINDING),
    ));
    app.finish();
    assert_eq!(
        app.world_mut()
            .query::<&crate::RegisteredPageBinding>()
            .iter(app.world())
            .count(),
        1
    );
    assert_eq!(
        app.world_mut()
            .query::<&crate::RegisteredCommandBinding>()
            .iter(app.world())
            .count(),
        1
    );
}

#[test]
fn repeated_registration_freezes_one_manifest_and_projection() {
    let mut app = App::new();
    app.add_plugins((
        RegistryPlugin,
        ManifestPlugin::new(Feature::MANIFEST),
        ManifestPlugin::new(Feature::MANIFEST),
        BindingPlugin::command(OPEN_COMMAND_BINDING),
    ));
    app.finish();
    app.finish();
    assert!(
        RegisteredManifest::from((
            Feature::MANIFEST,
            app.world_mut()
                .query::<&Registry>()
                .single(app.world())
                .unwrap()
        ))
        .0
        .is_some()
    );
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<FeatureManifestOwner<Feature>>>()
            .iter(app.world())
            .count(),
        1
    );
}

#[test]
#[should_panic(expected = "duplicate command `open`")]
fn aliases_cannot_claim_another_feature_command() {
    let mut app = App::new();
    app.add_plugins((
        RegistryPlugin,
        ManifestPlugin::new(Feature::MANIFEST),
        ManifestPlugin::new(Conflict::MANIFEST),
    ));
    app.finish();
}

#[test]
fn bundled_manifests_have_unique_ownership() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let mut manifests = Vec::new();
    for group in ["product", "sdk", "product/app"] {
        for entry in fs::read_dir(crates.join(group)).unwrap() {
            let crate_dir = entry.unwrap().path();
            let Some(path) = crate::manifest::ManifestLocation::try_from(crate_dir.as_path())
                .unwrap()
                .0
            else {
                continue;
            };
            let owner = path.display().to_string();
            let manifest =
                FeatureManifest::try_from(fs::read_to_string(&path).unwrap().as_str()).unwrap();
            manifests.push((owner, manifest));
        }
    }
    let entries: Vec<(&str, &FeatureManifest)> = manifests
        .iter()
        .map(|(owner, manifest)| (owner.as_str(), manifest))
        .collect();
    Claims::try_from(entries.as_slice()).unwrap();
    assert!(manifests.len() >= 20);
}

struct ExternalBindings;

impl ExternalBindings {
    const SOURCE: &'static str = r#"(
        pages: [(url: "vmux://bound/", title: "Bound", permissions: ["Allowed"])],
        commands: [(id: "bound.open", label: "Open", group: "File")],
    )"#;

    const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
        source: Self::SOURCE,
        cache: || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        },
        cli_commands: &[],
        marker: PhantomData,
    };
}

#[test]
fn external_registration_preserves_cached_bindings_and_refuses_changed_permissions_or_routes() {
    let page_binding = crate::PageBindingRegistration {
        owner: || FeatureId(TypeId::of::<ExternalBindings>()),
        source: ExternalBindings::MANIFEST.source,
        cache: ExternalBindings::MANIFEST.cache,
        type_name: type_name::<ExternalBindings>,
        selector: None,
        states: &["Allowed"],
    };
    let command_binding = crate::CommandBindingRegistration {
        owner: || FeatureId(TypeId::of::<ExternalBindings>()),
        source: ExternalBindings::MANIFEST.source,
        cache: ExternalBindings::MANIFEST.cache,
        selector: Some("bound.open"),
    };
    for source in [
        ExternalBindings::SOURCE.replace("Allowed", "Denied"),
        ExternalBindings::SOURCE.replace("vmux://bound/", "vmux://other/"),
        ExternalBindings::SOURCE.replace("bound.open", "bound.other"),
    ] {
        let mut app = App::new();
        app.add_plugins((
            RegistryPlugin,
            ManifestPlugin::<ExternalBindings>::from_manifest(
                FeatureManifest::try_from(source.as_str()).unwrap(),
            ),
            BindingPlugin::page(page_binding),
            BindingPlugin::command(command_binding),
        ));
        assert!(panic::catch_unwind(AssertUnwindSafe(|| app.finish())).is_err());
    }
    let source = ExternalBindings::SOURCE.replacen(
        '(',
        "(metadata: Some((id: \"bound\", version: \"1.0.0\")),",
        1,
    );
    let mut app = App::new();
    app.add_plugins((
        RegistryPlugin,
        crate::manifest::CompositionPlugin::default(),
        ManifestPlugin::<ExternalBindings>::from_manifest(
            FeatureManifest::try_from(source.as_str()).unwrap(),
        ),
        BindingPlugin::page(page_binding),
        BindingPlugin::command(command_binding),
    ));
    app.finish();
    app.cleanup();
    assert!(
        RegisteredManifest::from((
            ExternalBindings::MANIFEST,
            app.world_mut()
                .query::<&Registry>()
                .single(app.world())
                .unwrap()
        ))
        .0
        .is_some()
    );
}
