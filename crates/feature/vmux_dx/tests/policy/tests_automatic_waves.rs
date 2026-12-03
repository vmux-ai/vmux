use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn zero_policy_files_requires_zero_fragments_and_passes_with_automatic_proofs() {
    let repository = Repository::new();
    let _ = std::fs::remove_file(repository.0.path().join("ecs-policy.ron"));
    std::fs::create_dir_all(repository.0.path().join("crates/feature/demo/src")).unwrap();
    let loaded = Policy::load(repository.0.path()).expect("empty workspace without policy files");
    assert!(loaded.legacy.is_empty());
    assert!(loaded.boundaries.is_empty());
    repository.write("crates/feature/demo/src/lib.rs", "");
    repository.snapshot();
    let fetched = Policy::from_git(repository.0.path(), "origin/main")
        .expect("empty git tree without policy files");
    assert!(fetched.legacy.is_empty());
    assert!(fetched.boundaries.is_empty());
    repository.write("crates/feature/demo/ecs-policy.ron", "(legacy: [])");
    assert!(Policy::load(repository.0.path()).is_err());
    repository.snapshot();
    assert!(Policy::from_git(repository.0.path(), "origin/main").is_err());
}

#[test]
fn hosted_page_builders_store_schemas_and_app_extensions_prove_stateless_plugins() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn page() {} #[proc_macro_attribute] pub fn store() {} #[proc_macro_attribute] pub fn ui_state() {}",
    );
    inventory.source(
        "crates/util/vmux_page/src/lib.rs",
        "pub use vmux_macro::page;",
    );
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "pub use vmux_macro::ui_state;",
    );
    inventory.source(
        "crates/util/vmux_ecs/src/page.rs",
        "pub struct HostedPage; impl HostedPage { pub fn page(_url: &str, _title: &str) -> Self { Self } pub fn subtree(_url: &str, _title: &str) -> Self { Self } }",
    );
    inventory.source(
        "crates/util/vmux_ecs/src/lib.rs",
        "pub mod page; pub mod store; pub mod ui_state; pub use vmux_macro::store;",
    );
    inventory.source(
        "crates/util/vmux_ecs/src/store.rs",
        "use std::marker::PhantomData; use bevy_app::{App, Plugin}; pub struct SchemaPlugin<S>(PhantomData<fn() -> S>); impl<S> Default for SchemaPlugin<S> { fn default() -> Self { Self(PhantomData) } } impl<S> Plugin for SchemaPlugin<S> { fn build(&self, _app: &mut App) {} } pub struct Types<S>(PhantomData<fn() -> S>);",
    );
    inventory.source(
        "crates/util/vmux_ecs/src/ui_state.rs",
        "use std::marker::PhantomData; use bevy_app::{App, Plugin}; pub struct UiStatePlugin<S>(PhantomData<fn() -> S>); impl<S> Default for UiStatePlugin<S> { fn default() -> Self { Self(PhantomData) } } impl<S> Plugin for UiStatePlugin<S> { fn build(&self, _app: &mut App) {} }",
    );
    inventory.source(
        "crates/feature/vmux_feature/src/lib.rs",
        "pub mod manifest;",
    );
    inventory.source(
        "crates/feature/vmux_feature/src/manifest.rs",
        "use std::marker::PhantomData; use bevy_app::{App, Plugin}; pub struct FeaturePlugin<M>(PhantomData<fn() -> M>); impl<M> Default for FeaturePlugin<M> { fn default() -> Self { Self(PhantomData) } } impl<M> Plugin for FeaturePlugin<M> { fn build(&self, _app: &mut App) {} }",
    );
    inventory.source("crates/feature/vmux_layout/src/lib.rs", "pub mod host;");
    inventory.source(
        "crates/feature/vmux_layout/src/host.rs",
        "pub mod hosted_page;",
    );
    inventory.source(
        "crates/feature/vmux_layout/src/host/hosted_page.rs",
        "use std::marker::PhantomData; use bevy_app::{App, Plugin}; pub struct HostedUiPlugin<M>(PhantomData<fn() -> M>); impl<M> HostedUiPlugin<M> { pub fn new<T>(_manifest: T) -> Self { Self(PhantomData) } } impl<M> Plugin for HostedUiPlugin<M> { fn build(&self, _app: &mut App) {} }",
    );
    inventory.source(
        "crates/feature/sample/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use vmux_ecs::page::HostedPage; use vmux_ecs::store::{SchemaPlugin, Types}; use vmux_ecs::ui_state::UiStatePlugin; use vmux_feature::manifest::FeaturePlugin; use vmux_layout::host::hosted_page::HostedUiPlugin; #[derive(Component, Default)] struct State; #[vmux_api::ui_state] struct View { id: u64 } #[vmux_page::page] struct HostedMarker; #[vmux_ecs::store(State)] struct SampleStore; type SampleStoreTypes = Types<SampleStore>; struct Plain; type BadStoreTypes = Types<Plain>; fn tick(_: Query<&State>) {} #[vmux_page::page] struct PagePlugin; impl Plugin for PagePlugin { fn build(&self, app: &mut App) { app.add_plugins((FeaturePlugin::<State>::default(), HostedUiPlugin::<State>::new(Self::manifest()), Self::manifest().plugin().hosted(HostedPage::page(Self::url(), \"Sample\")), HostedMarker::manifest().plugin().hosted(HostedPage::subtree(HostedMarker::url(), \"Sub\")), SchemaPlugin::<SampleStore>::default(), UiStatePlugin::<View>::default())).register_stored::<State>().add_agent_message::<State>().add_agent_request::<State>().add_systems(Update, tick); } } #[vmux_page::page] struct CompositePlugin; impl Plugin for CompositePlugin { fn build(&self, app: &mut App) { app.add_plugins((FeaturePlugin::<State>::default(), HostedUiPlugin::<State>::new(Self::manifest()), PagePlugin)); } } struct SpoofPlugin; impl Plugin for SpoofPlugin { fn build(&self, app: &mut App) { app.add_plugins(Self::manifest().plugin().hosted(HostedPage::page(Self::url(), \"Bad\"))).add_systems(Update, tick); } }",
    );
    inventory.resolve_usage();
    for key in [
        "crates/feature/sample/src/lib.rs||struct:HostedMarker",
        "crates/feature/sample/src/lib.rs||struct:SampleStore",
        "crates/feature/sample/src/lib.rs||alias:SampleStoreTypes",
        "crates/feature/sample/src/lib.rs||struct:PagePlugin",
        "crates/feature/sample/src/lib.rs||impl:Plugin for PagePlugin",
        "crates/feature/sample/src/lib.rs||struct:CompositePlugin",
        "crates/feature/sample/src/lib.rs||impl:Plugin for CompositePlugin",
    ] {
        assert!(
            inventory.automatic_boundary(&inventory.entries[key]),
            "expected proved boundary: {key}"
        );
    }
    for key in [
        "crates/feature/sample/src/lib.rs||alias:BadStoreTypes",
        "crates/feature/sample/src/lib.rs||struct:SpoofPlugin",
        "crates/feature/sample/src/lib.rs||impl:Plugin for SpoofPlugin",
    ] {
        assert!(
            !inventory.automatic_boundary(&inventory.entries[key]),
            "expected rejected boundary: {key}"
        );
    }
}

#[test]
fn story_catalog_proves_referenced_dioxus_story_components_only() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn page() {} #[proc_macro_attribute] pub fn ui_state() {} #[proc_macro_attribute] pub fn story_catalog() {}",
    );
    inventory.source(
        "crates/util/vmux_page/src/lib.rs",
        "pub use vmux_macro::page;",
    );
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "pub use vmux_macro::ui_state;",
    );
    inventory.source(
        "crates/feature/gallery/src/lib.rs",
        "use dioxus::prelude::*; #[vmux_api::ui_state] struct GalleryUiState { id: u64 } #[vmux_macro::story_catalog(state = GalleryUiState)] enum Story { #[story(metadata = \"a.ron\", component = Preview)] Button } #[vmux_page::page(component = Page, states = [GalleryUiState])] struct GalleryPage; #[component] fn Page() -> Element { let _ = Story::Button; rsx! { div {} } } #[component] fn Preview() -> Element { rsx! { SubPreview {} } } #[component] fn SubPreview() -> Element { rsx! { div {} } } #[component] fn Orphan() -> Element { rsx! { div {} } }",
    );
    inventory.resolve_usage();
    for key in [
        "crates/feature/gallery/src/lib.rs||fn:Page",
        "crates/feature/gallery/src/lib.rs||fn:Preview",
        "crates/feature/gallery/src/lib.rs||fn:SubPreview",
    ] {
        assert!(
            inventory.automatic_boundary(&inventory.entries[key]),
            "expected proved story renderer: {key}"
        );
    }
    assert!(
        !inventory
            .automatic_boundary(&inventory.entries["crates/feature/gallery/src/lib.rs||fn:Orphan"])
    );
}

#[test]
fn registered_compiler_helpers_moonshine_observers_and_git_test_fixtures_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/feature/lint_demo/src/lib.rs",
        "use rustc_lint::{LateLintPass, LintStore}; use rustc_session::Session; struct Helper { count: usize } impl Helper { fn add(&mut self) { self.count += 1; } } struct Unregistered { count: usize } struct Pass { helper: Helper } impl LateLintPass for Pass {} #[unsafe(no_mangle)] fn register_lints(_: &Session, store: &mut LintStore) { store.register_late_lint_pass(Box::new(|_| Box::new(Pass { helper: Helper { count: 0 } }))); }",
    );
    inventory.source(
        "crates/feature/store_demo/src/lib.rs",
        "use bevy_app::{App, Plugin}; use moonshine_save::prelude::{load_on, save_on}; struct Filter; struct StorePlugin; impl Plugin for StorePlugin { fn build(&self, app: &mut App) { app.add_observer(save_on::<Filter>).add_observer(load_on::<Filter>); } } #[cfg(test)] mod tests { use std::process::Command; use std::sync::mpsc; struct SyncFixture { tx: mpsc::Sender<()> } impl SyncFixture { fn new() -> Self { let (tx, _) = mpsc::channel(); Self { tx } } } impl Drop for SyncFixture { fn drop(&mut self) {} } struct GitRepo; impl GitRepo { fn init() { let _ = Command::new(\"git\").arg(\"init\"); } } #[test] fn runs() { let _ = (SyncFixture::new(), GitRepo::init()); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/lint_demo/src/lib.rs||struct:Helper",
        "crates/feature/lint_demo/src/lib.rs||impl:Helper",
        "crates/feature/store_demo/src/lib.rs||struct:StorePlugin",
        "crates/feature/store_demo/src/lib.rs||impl:Plugin for StorePlugin",
    ] {
        assert!(
            inventory.automatic_boundary(&inventory.entries[key]),
            "expected proved boundary: {key}"
        );
    }
    assert!(!inventory.automatic_boundary(
        &inventory.entries["crates/feature/lint_demo/src/lib.rs||struct:Unregistered"]
    ));
    for key in [
        "crates/feature/store_demo/src/lib.rs|tests|struct:SyncFixture",
        "crates/feature/store_demo/src/lib.rs|tests|impl:SyncFixture",
        "crates/feature/store_demo/src/lib.rs|tests|struct:GitRepo",
        "crates/feature/store_demo/src/lib.rs|tests|impl:GitRepo",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved test fixture: {key}"
        );
    }
}

#[test]
fn pre_world_unit_enums_build_scripts_and_integration_test_fixtures_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/kind.rs",
        "pub(crate) enum Direction { Host, Ui } pub(crate) enum Command { Run(String), Stop }",
    );
    inventory.source(
        "scripts/ui_build.rs",
        "fn main() { println!(\"cargo:rerun-if-changed=x\"); }",
    );
    inventory.source(
        "examples/demo/src/lib.rs",
        "pub struct ProdLeak { count: u32 }",
    );
    inventory.source(
        "examples/demo/tests/flow.rs",
        "struct Harness { count: u32 } impl Harness { fn new() -> Self { Self { count: 1 } } } struct UnusedFixture { x: u32 } #[test] fn runs() { let _ = (Harness::new(), demo::ProdLeak { count: 0 }); }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    assert!(inventory.automatic_enum_purpose(
        &inventory.entries["crates/util/vmux_macro/src/kind.rs||enum:Direction"],
        &policy
    ));
    assert!(!inventory.automatic_enum_purpose(
        &inventory.entries["crates/util/vmux_macro/src/kind.rs||enum:Command"],
        &policy
    ));
    assert!(inventory.automatic_boundary(&inventory.entries["scripts/ui_build.rs||fn:main"]));
    for key in [
        "examples/demo/tests/flow.rs||struct:Harness",
        "examples/demo/tests/flow.rs||impl:Harness",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved integration test fixture: {key}"
        );
    }
    for key in [
        "examples/demo/tests/flow.rs||struct:UnusedFixture",
        "examples/demo/src/lib.rs||struct:ProdLeak",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected rejected declaration: {key}"
        );
    }
    let multi = Inventory::fixture(
        "use std::any::TypeId; use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; #[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)] struct PairSet(TypeId); impl PairSet { fn of<K: 'static, T: 'static>() -> Self { Self(TypeId::of::<(K, T)>()) } } fn tick() {} struct PairPlugin; impl Plugin for PairPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, tick.after(PairSet::of::<u32, u64>())); } }",
    );
    assert!(multi.automatic_boundary(&multi.entries[&multi.key("struct:PairPlugin")]));
    assert!(multi.automatic_boundary(&multi.entries[&multi.key("impl:Plugin for PairPlugin")]));
}

#[test]
fn owned_consts_inventory_macros_contract_conversions_and_dioxus_launch_roots_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn contract() {}",
    );
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "pub use vmux_macro::contract; #[contract] pub struct WireValue(pub u32);",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use vmux_api::WireValue; const OWNED_LIMIT: usize = 8; const ORPHAN_LIMIT: usize = 9; #[derive(Component)] struct State(u32); impl State { fn limit(&self) -> usize { OWNED_LIMIT } } struct Unowned(u32); impl From<State> for WireValue { fn from(value: State) -> Self { Self(value.0) } } impl From<Unowned> for WireValue { fn from(value: Unowned) -> Self { Self(value.0) } } fn read(states: Query<&State>) { let _ = states; } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, read); } } pub struct Entry { pub name: &'static str } inventory::collect!(Entry); inventory::submit!(Entry { name: \"demo\" });",
    );
    inventory.source(
        "website/src/lib.rs",
        "use dioxus::prelude::*; fn format_label(value: &str) -> String { value.to_string() } fn orphan_helper(value: &str) -> String { value.to_string() } #[derive(Routable, Clone, PartialEq)] pub enum Route { #[layout(Shell)] #[route(\"/\")] Home {} } #[component] fn Shell() -> Element { rsx! { div {} } } #[component] fn Home() -> Element { let _ = format_label(\"ok\"); rsx! { div {} } } #[component] fn OrphanView() -> Element { rsx! { div {} } } #[component] pub fn App() -> Element { let _ = Route::Home {}; rsx! { div {} } }",
    );
    inventory.source(
        "website/src/main.rs",
        "use dioxus::prelude::*; use vmux_website::App; fn main() { dioxus::LaunchBuilder::new().launch(App); }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||const:OWNED_LIMIT",
        "crates/feature/demo/src/lib.rs||impl:From < State > for WireValue",
        "crates/feature/demo/src/lib.rs||macro:inventory :: collect",
        "crates/feature/demo/src/lib.rs||macro:inventory :: submit",
        "website/src/lib.rs||fn:App",
        "website/src/lib.rs||enum:Route",
        "website/src/lib.rs||fn:Home",
        "website/src/lib.rs||fn:Shell",
        "website/src/lib.rs||fn:format_label",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved declaration: {key}"
        );
    }
    assert!(inventory.automatic_enum_purpose(
        &inventory.entries["website/src/lib.rs||enum:Route"],
        &policy
    ));
    for key in [
        "crates/feature/demo/src/lib.rs||const:ORPHAN_LIMIT",
        "crates/feature/demo/src/lib.rs||impl:From < Unowned > for WireValue",
        "website/src/lib.rs||fn:OrphanView",
        "website/src/lib.rs||fn:orphan_helper",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected rejected declaration: {key}"
        );
    }
}

#[test]
fn ecs_commands_and_serde_dtos_prove_used_boundaries_and_reject_dead_or_unsafe_models() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn contract() {}",
    );
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "pub use vmux_macro::contract;",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use serde::{Deserialize, Serialize}; use std::sync::Mutex; struct CommitCmd(u32); impl Command for CommitCmd { fn apply(self, _world: &mut World) {} } struct DeadCmd(u32); impl Command for DeadCmd { fn apply(self, _world: &mut World) {} } #[derive(Deserialize, Serialize)] struct ChildDto { name: String } #[derive(Deserialize, Serialize)] enum WireInput { Named(ChildDto), Empty } #[derive(Deserialize)] struct DeadDto { x: u32 } #[derive(Deserialize)] struct LockedDto { lock: Mutex<u32> } #[vmux_api::contract] struct WireContract { value: String } struct UnownedModel { value: String } impl TryFrom<&WireContract> for serde_json::Value { type Error = (); fn try_from(_: &WireContract) -> Result<Self, ()> { Err(()) } } impl TryFrom<&UnownedModel> for serde_json::Value { type Error = (); fn try_from(_: &UnownedModel) -> Result<Self, ()> { Err(()) } } #[derive(Component)] struct State(u32); fn run(states: Query<&State>, mut commands: Commands) { let _ = (states, WireInput::Empty, LockedDto { lock: Mutex::new(0) }); commands.queue(CommitCmd(1)); } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, run); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||struct:CommitCmd",
        "crates/feature/demo/src/lib.rs||impl:Command for CommitCmd",
        "crates/feature/demo/src/lib.rs||enum:WireInput",
        "crates/feature/demo/src/lib.rs||struct:ChildDto",
        "crates/feature/demo/src/lib.rs||impl:TryFrom < & WireContract > for serde_json :: Value",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved command or serde DTO: {key}"
        );
    }
    assert!(inventory.automatic_enum_purpose(
        &inventory.entries["crates/feature/demo/src/lib.rs||enum:WireInput"],
        &policy
    ));
    for key in [
        "crates/feature/demo/src/lib.rs||struct:DeadCmd",
        "crates/feature/demo/src/lib.rs||struct:DeadDto",
        "crates/feature/demo/src/lib.rs||struct:LockedDto",
        "crates/feature/demo/src/lib.rs||impl:TryFrom < & UnownedModel > for serde_json :: Value",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected rejected declaration: {key}"
        );
    }
}

#[test]
fn patch_pre_world_and_required_relationship_targets_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "patches/cargo-packager/src/package/mod.rs",
        "pub fn package() {} pub fn helper() {}",
    );
    inventory.source(
        "patches/bevy_cef_debug_render_process-0.5.2/src/main.rs",
        "fn main() {} fn unrelated() {}",
    );
    inventory.script(
        "scripts/hooks/pre-push",
        "#!/bin/sh\nexec cargo fmt --check\n",
    );
    inventory.script("scripts/install.sh", "#!/bin/sh\necho install\n");
    inventory.script("scripts/other.sh", "#!/bin/sh\necho other\n");
    inventory.source(
        "patches/bevy_window-0.20.1/src/window.rs",
        "use bevy_ecs::prelude::*; #[derive(Component)] #[relationship(relationship_target = crate::monitor::HasWindows)] pub struct OnMonitor(pub Entity);",
    );
    inventory.source(
        "patches/bevy_window-0.20.1/src/monitor.rs",
        "use bevy_ecs::prelude::*; #[derive(Component)] #[require(HasWindows)] pub struct Monitor; #[derive(Component, Default)] #[relationship_target(relationship = crate::window::OnMonitor)] pub struct HasWindows(Vec<Entity>); #[derive(Component, Default)] #[require(UnusedRequired)] pub struct Checked; #[derive(Component, Default)] pub struct UnusedRequired; fn read(monitors: Query<&Monitor>, checked: Query<&Checked>) { let _ = (monitors, checked); } struct RootPlugin; impl bevy_app::Plugin for RootPlugin { fn build(&self, app: &mut bevy_app::App) { app.add_systems(bevy_app::Update, read); } }",
    );
    inventory.source(
        "patches/bevy_world_serialization-0.20.1/src/lib.rs",
        "use bevy_ecs::prelude::*; pub struct WorldAsset; #[derive(Component)] pub struct WorldAssetRoot(pub WorldAsset); fn spawn(roots: Query<&WorldAssetRoot>) { let _ = roots; } struct WorldPlugin; impl bevy_app::Plugin for WorldPlugin { fn build(&self, app: &mut bevy_app::App) { app.add_systems(bevy_app::Update, spawn); } }",
    );
    inventory.resolve_usage();
    let asset_key = "patches/bevy_world_serialization-0.20.1/src/lib.rs||struct:WorldAsset";
    let asset_fp = inventory.entries[asset_key].fingerprint.clone();
    let policy = Policy {
        upstream: vec![Upstream {
            package: "bevy_world_serialization".into(),
            version: "0.20.1".into(),
            archive_sha256: "0".repeat(64),
            entries: BTreeMap::from([(asset_key.into(), asset_fp)]),
        }],
        ..Default::default()
    };
    for key in [
        "patches/cargo-packager/src/package/mod.rs||fn:package",
        "patches/cargo-packager/src/package/mod.rs||fn:helper",
        "patches/bevy_cef_debug_render_process-0.5.2/src/main.rs||fn:main",
        "scripts/hooks/pre-push||script",
        "scripts/install.sh||script",
        "patches/bevy_window-0.20.1/src/monitor.rs||struct:HasWindows",
        "patches/bevy_world_serialization-0.20.1/src/lib.rs||struct:WorldAssetRoot",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved entry: {key}"
        );
    }
    for key in [
        "patches/bevy_cef_debug_render_process-0.5.2/src/main.rs||fn:unrelated",
        "scripts/other.sh||script",
        "patches/bevy_window-0.20.1/src/monitor.rs||struct:UnusedRequired",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected rejected entry: {key}"
        );
    }
}

#[test]
fn wave4_error_types_stateless_adapters_tokio_tests_and_entrypoints_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/app/vmux_cli/src/main.rs",
        "fn main() {} fn unowned_helper() {}",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use thiserror::Error; #[derive(Debug, Error)] enum ParseError { #[error(\"bad\")] Bad(String) } #[derive(Debug, Error)] enum DeadError { #[error(\"dead\")] Dead } struct UrlCodec; impl UrlCodec { fn parse(_: &str) -> Result<u32, ParseError> { Ok(1) } } struct DeadCodec; impl DeadCodec { fn parse() {} } const MAX_LEN: usize = 64; struct StatePlugin; #[derive(Component)] struct State(u32); fn run(states: Query<&State>) { let _ = (states, UrlCodec::parse(\"x\"), MAX_LEN); } impl Plugin for StatePlugin { fn build(&self, app: &mut App) { app.add_systems(Update, run); } } #[cfg(test)] mod tests { struct AsyncHarness(u32); #[tokio::test] async fn checks_async() { let _ = AsyncHarness(1); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/app/vmux_cli/src/main.rs||fn:main",
        "crates/feature/demo/src/lib.rs||enum:ParseError",
        "crates/feature/demo/src/lib.rs||struct:UrlCodec",
        "crates/feature/demo/src/lib.rs||impl:UrlCodec",
        "crates/feature/demo/src/lib.rs||const:MAX_LEN",
        "crates/feature/demo/src/lib.rs|tests|fn:checks_async",
        "crates/feature/demo/src/lib.rs|tests|struct:AsyncHarness",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 4 entry: {key}"
        );
    }
    assert!(inventory.automatic_enum_purpose(
        &inventory.entries["crates/feature/demo/src/lib.rs||enum:ParseError"],
        &policy
    ));
    for key in [
        "crates/app/vmux_cli/src/main.rs||fn:unowned_helper",
        "crates/feature/demo/src/lib.rs||enum:DeadError",
        "crates/feature/demo/src/lib.rs||struct:DeadCodec",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected rejected Wave 4 entry: {key}"
        );
    }
}

#[test]
fn wave5_copy_handles_borrowed_parsers_and_renderer_contract_impls_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn contract() {} #[proc_macro_attribute] pub fn ui_state() {} #[proc_macro_attribute] pub fn page() {}",
    );
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "pub use vmux_macro::{contract, ui_state};",
    );
    inventory.source(
        "crates/util/vmux_page/src/lib.rs",
        "pub use vmux_macro::page;",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use core::marker::{Copy, PhantomData}; use dioxus::prelude::*; #[derive(Clone, Copy)] struct HandleId(u32); impl HandleId { fn raw(self) -> u32 { self.0 } } #[derive(Clone, Copy)] struct DeadHandle(u32); struct Parser<'a>(&'a str); impl<'a> Parser<'a> { fn len(&self) -> usize { self.0.len() } } struct PhantomCache<'a>(Vec<u32>, PhantomData<&'a ()>); struct DeadParser<'a>(&'a str); #[vmux_api::ui_state] struct DemoState { label: String } #[vmux_api::contract] struct Preset { name: String } impl Preset { fn label(&self) -> &str { &self.name } } #[vmux_page::page(component = DemoView, states = [DemoState])] struct DemoPage; #[component] fn DemoView(preset: Preset) -> Element { let _ = preset.label(); rsx! { div {} } } #[derive(Component)] struct State(u32); fn run(states: Query<&State>) { let _ = (states, HandleId(1).raw(), Parser(\"a\").len(), PhantomCache(Vec::new(), PhantomData)); } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, run); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||struct:HandleId",
        "crates/feature/demo/src/lib.rs||impl:HandleId",
        "crates/feature/demo/src/lib.rs||struct:Parser",
        "crates/feature/demo/src/lib.rs||impl:Parser < 'a >",
        "crates/feature/demo/src/lib.rs||impl:Preset",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 5 entry: {key}"
        );
    }
    for key in [
        "crates/feature/demo/src/lib.rs||struct:DeadHandle",
        "crates/feature/demo/src/lib.rs||struct:DeadParser",
        "crates/feature/demo/src/lib.rs||struct:PhantomCache",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected rejected Wave 5 entry: {key}"
        );
    }
}

#[test]
fn wave6_drop_guards_cef_ffi_and_contract_enums_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn contract() {}",
    );
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "pub use vmux_macro::contract;",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; struct Lease(u32); impl Drop for Lease { fn drop(&mut self) {} } struct DeadLease(u32); impl Drop for DeadLease { fn drop(&mut self) {} } #[vmux_api::contract] enum ToolChoice { First(String), Second } #[derive(Component)] enum Mode { Idle, Active } fn run(modes: Query<&Mode>) { let _ = (modes, Lease(1), ToolChoice::Second); } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, run); } }",
    );
    inventory.source(
        "patches/bevy_cef_core-0.5.2/src/handler.rs",
        "use cef::ImplLoadHandler; const MAGIC: u32 = 1; struct LoadBuilder; impl ImplLoadHandler for LoadBuilder { fn on_load(&self) { let _ = helper(); } } fn helper() -> u32 { MAGIC } struct Unrelated(u32);",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||struct:Lease",
        "crates/feature/demo/src/lib.rs||impl:Drop for Lease",
        "patches/bevy_cef_core-0.5.2/src/handler.rs||struct:LoadBuilder",
        "patches/bevy_cef_core-0.5.2/src/handler.rs||impl:ImplLoadHandler for LoadBuilder",
        "patches/bevy_cef_core-0.5.2/src/handler.rs||fn:helper",
        "patches/bevy_cef_core-0.5.2/src/handler.rs||const:MAGIC",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 6 entry: {key}"
        );
    }
    for key in [
        "crates/feature/demo/src/lib.rs||enum:ToolChoice",
        "crates/feature/demo/src/lib.rs||enum:Mode",
    ] {
        assert!(
            inventory.automatic_enum_purpose(&inventory.entries[key], &policy),
            "expected proved Wave 6 enum purpose: {key}"
        );
    }
    for key in [
        "crates/feature/demo/src/lib.rs||struct:DeadLease",
        "patches/bevy_cef_core-0.5.2/src/handler.rs||struct:Unrelated",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected rejected Wave 6 entry: {key}"
        );
    }
}

#[test]
fn wave7_ui_state_projections_tuple_event_lists_and_test_impls_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn ui_state() {} #[proc_macro_attribute] pub fn ui_state_patch() {}",
    );
    inventory.source(
        "crates/util/vmux_api/src/ui_state.rs",
        "pub trait UiStateProjection<P> { fn apply(&mut self, patch: P); }",
    );
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "pub mod ui_state; pub use ui_state::UiStateProjection; pub use vmux_macro::{ui_state, ui_state_patch};",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use vmux_api::UiStateProjection; #[vmux_api::ui_state] struct DemoState { count: u32 } #[vmux_api::ui_state_patch] struct DemoPatch { count: u32 } struct PlainPatch { count: u32 } impl UiStateProjection<DemoPatch> for DemoState { fn apply(&mut self, patch: DemoPatch) { self.count = patch.count; } } impl UiStateProjection<PlainPatch> for DemoState { fn apply(&mut self, patch: PlainPatch) { self.count = patch.count; } } #[cfg(test)] mod tests { use super::*; impl DemoState { fn sample() -> Self { Self { count: 1 } } } #[test] fn checks_sample() { let _ = DemoState::sample(); } }",
    );
    inventory.source(
        "patches/bevy_cef-0.5.2/src/common/ipc/ui_event.rs",
        "pub trait UiEventList {} impl<T0> UiEventList for (T0,) {}",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||impl:UiStateProjection < DemoPatch > for DemoState",
        "crates/feature/demo/src/lib.rs|tests|impl:DemoState",
        "patches/bevy_cef-0.5.2/src/common/ipc/ui_event.rs||impl:UiEventList for (T0 ,)",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 7 entry: {key}"
        );
    }
    assert!(
        !inventory.canonical(
            &inventory.entries
                ["crates/feature/demo/src/lib.rs||impl:UiStateProjection < PlainPatch > for DemoState"],
            &policy,
            &mut BTreeSet::new()
        ),
        "expected rejected plain patch projection"
    );
}

#[test]
fn closure_parser_visitors_static_traits_and_nested_job_inputs_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use syn::visit::Visit; struct AstScan(u32); impl<'ast> Visit<'ast> for AstScan {} struct DeadScan(u32); impl<'ast> Visit<'ast> for DeadScan {} trait StepContract { fn kind(&self) -> u32; } trait DynEngine { fn run(&self); } struct Lease(u32); impl Drop for Lease { fn drop(&mut self) {} } impl StepContract for Lease { fn kind(&self) -> u32 { self.0 } } #[derive(Component)] struct Step(u32); #[derive(Resource)] struct BadBox { engine: Box<dyn DynEngine> } fn tick(steps: Query<&Step>) { let _ = (steps, AstScan(0), Lease(1)); } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, tick); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||struct:AstScan",
        "crates/feature/demo/src/lib.rs||impl:Visit < 'ast > for AstScan",
        "crates/feature/demo/src/lib.rs||trait:StepContract",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved closure entry: {key}"
        );
    }
    for key in [
        "crates/feature/demo/src/lib.rs||struct:DeadScan",
        "crates/feature/demo/src/lib.rs||trait:DynEngine",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected rejected closure entry: {key}"
        );
    }
}

#[test]
fn wave8_native_io_handle_adapters_prove_used_wrappers_and_reject_plain_or_dead_structs() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use std::sync::mpsc::Receiver; use taffy::TaffyTree; struct TaffyCell { tree: TaffyTree<()> } impl TaffyCell { fn clear(&mut self) {} } struct Inbox { rx: Receiver<u32> } struct DeadHandle { rx: Receiver<u32> } struct PlainModel { items: Vec<String> } #[derive(Component)] struct State(u32); fn run(states: Query<&State>) { let _ = (states, std::mem::size_of::<TaffyCell>(), std::mem::size_of::<Inbox>(), PlainModel { items: Vec::new() }); } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, run); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||struct:TaffyCell",
        "crates/feature/demo/src/lib.rs||impl:TaffyCell",
        "crates/feature/demo/src/lib.rs||struct:Inbox",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 8 native IO handle: {key}"
        );
    }
    for key in [
        "crates/feature/demo/src/lib.rs||struct:DeadHandle",
        "crates/feature/demo/src/lib.rs||struct:PlainModel",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected rejected Wave 8 entry: {key}"
        );
    }
}

#[test]
fn wave9_query_filter_aliases_and_libc_io_handles_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use bevy_ecs::query::Changed as ComponentChanged; struct Pid(libc::pid_t); impl Pid { fn raw(&self) -> libc::pid_t { self.0 } } struct AddressModel { addr: std::net::SocketAddr, items: Vec<String> } #[derive(Component)] struct Root(u32); #[derive(Component)] struct Loaded; type ChangedRoots<'w, 's> = Query<'w, 's, &'static Root, ComponentChanged<Root>>; type Unloaded = (Without<Loaded>,); fn run(changed: ChangedRoots, unloaded: Query<&Root, Unloaded>) { let _ = (changed, unloaded, Pid(1).raw(), std::mem::size_of::<AddressModel>()); } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, run); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/feature/demo/src/lib.rs||struct:Pid",
        "crates/feature/demo/src/lib.rs||impl:Pid",
        "crates/feature/demo/src/lib.rs||alias:ChangedRoots",
        "crates/feature/demo/src/lib.rs||alias:Unloaded",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 9 entry: {key}"
        );
    }
    assert!(
        !inventory.canonical(
            &inventory.entries["crates/feature/demo/src/lib.rs||struct:AddressModel"],
            &policy,
            &mut BTreeSet::new()
        ),
        "expected SocketAddr value model to stay rejected"
    );
}

#[test]
fn wave10_cross_crate_dtos_renderer_helpers_and_timer_plugins_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_macro/src/lib.rs",
        "#[proc_macro_attribute] pub fn contract() {} #[proc_macro_attribute] pub fn ui_state() {} #[proc_macro_attribute] pub fn page() {}",
    );
    inventory.source(
        "crates/util/vmux_page/src/lib.rs",
        "pub use vmux_macro::page;",
    );
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "pub use vmux_macro::{contract, ui_state}; use serde::{Deserialize, Serialize}; #[derive(Deserialize, Serialize)] pub struct WirePayload { pub label: String } #[vmux_api::contract] pub struct SharedCard { pub title: String } impl SharedCard { pub fn headline(&self) -> &str { &self.title } } #[vmux_api::ui_state] pub struct DemoState { pub count: u32 }",
    );
    inventory.source(
        "crates/util/vmux_ui/src/lib.rs",
        "use dioxus::prelude::*; pub fn class_join(a: &str) -> String { a.to_string() } #[component] pub fn Badge() -> Element { rsx! { span { class: class_join(\"x\") } } }",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use dioxus::prelude::*; use vmux_api::{DemoState, SharedCard, WirePayload}; use vmux_ui::{Badge, class_join}; #[vmux_page::page(component = DemoPage, states = [DemoState])] struct PageDef; #[component] fn DemoPage(card: SharedCard) -> Element { let _ = (card.headline(), class_join(\"y\")); rsx! { Badge {} } } #[derive(Component)] struct Item(u32); fn tick(items: Query<&Item>) { let _ = (items, std::mem::size_of::<WirePayload>(), std::mem::size_of::<SharedCard>()); } struct TimedPlugin; impl TimedPlugin { pub const PERIOD: u64 = 60; } impl Plugin for TimedPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, tick.run_if(bevy::time::common_conditions::on_timer(std::time::Duration::from_secs(60)))); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/util/vmux_api/src/lib.rs||struct:WirePayload",
        "crates/util/vmux_api/src/lib.rs||impl:SharedCard",
        "crates/util/vmux_ui/src/lib.rs||fn:Badge",
        "crates/util/vmux_ui/src/lib.rs||fn:class_join",
        "crates/feature/demo/src/lib.rs||struct:TimedPlugin",
        "crates/feature/demo/src/lib.rs||impl:TimedPlugin",
        "crates/feature/demo/src/lib.rs||impl:Plugin for TimedPlugin",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 10 entry: {key}"
        );
    }
}

#[test]
fn wave11_rkyv_dtos_copy_scalar_enums_and_map_serde_fields_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/util/vmux_api/src/lib.rs",
        "use serde::{Deserialize, Serialize}; use std::collections::BTreeMap; #[derive(Clone, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)] pub enum WireFrame { Ping, Data(Vec<u8>) } #[derive(Clone, Deserialize, Serialize)] pub struct MapSettings { pub entries: BTreeMap<String, String> }",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use vmux_api::{MapSettings, WireFrame}; #[derive(Clone, Copy)] enum UnitVal { Auto, Px(f32) } #[derive(Component)] struct Holder { val: UnitVal, frame: Option<WireFrame>, cfg: MapSettings } fn run(holders: Query<&Holder>) { let _ = holders; } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, run); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/util/vmux_api/src/lib.rs||enum:WireFrame",
        "crates/util/vmux_api/src/lib.rs||struct:MapSettings",
        "crates/feature/demo/src/lib.rs||enum:UnitVal",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 11 entry: {key}"
        );
    }
    assert!(inventory.automatic_enum_purpose(
        &inventory.entries["crates/util/vmux_api/src/lib.rs||enum:WireFrame"],
        &policy
    ));
    assert!(inventory.automatic_enum_purpose(
        &inventory.entries["crates/feature/demo/src/lib.rs||enum:UnitVal"],
        &policy
    ));
}

#[test]
fn wave12_binary_helpers_owned_aliases_and_transitive_consts_prove_safely() {
    let mut inventory = Inventory::default();
    inventory.source(
        "crates/app/demo_cli/src/main.rs",
        "fn main() { Bootstrap::init(); run(); } fn run() {} fn orphan() {} struct Bootstrap; impl Bootstrap { fn init() {} }",
    );
    inventory.source(
        "crates/feature/demo/src/lib.rs",
        "use bevy_app::{App, Plugin, Update}; use bevy_ecs::prelude::*; use std::fmt; #[derive(Debug)] struct DemoError; impl fmt::Display for DemoError { fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(\"e\") } } impl std::error::Error for DemoError {} type DemoResult<T> = std::result::Result<T, DemoError>; type DeadAlias<T> = std::result::Result<T, DemoError>; const BASE: u64 = 1024; const SCALED: u64 = BASE * 1024; #[derive(Component)] struct State(u64); fn tick(states: Query<&State>) { let _: DemoResult<u64> = Ok(SCALED); let _ = states; } struct DemoPlugin; impl Plugin for DemoPlugin { fn build(&self, app: &mut App) { app.add_systems(Update, tick); } }",
    );
    inventory.resolve_usage();
    let policy = Policy::default();
    for key in [
        "crates/app/demo_cli/src/main.rs||fn:main",
        "crates/app/demo_cli/src/main.rs||fn:run",
        "crates/app/demo_cli/src/main.rs||struct:Bootstrap",
        "crates/app/demo_cli/src/main.rs||impl:Bootstrap",
        "crates/feature/demo/src/lib.rs||alias:DemoResult",
        "crates/feature/demo/src/lib.rs||const:SCALED",
        "crates/feature/demo/src/lib.rs||const:BASE",
    ] {
        assert!(
            inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected proved Wave 12 entry: {key}"
        );
    }
    for key in [
        "crates/app/demo_cli/src/main.rs||fn:orphan",
        "crates/feature/demo/src/lib.rs||alias:DeadAlias",
    ] {
        assert!(
            !inventory.canonical(&inventory.entries[key], &policy, &mut BTreeSet::new()),
            "expected rejected Wave 12 entry: {key}"
        );
    }
}
