use super::*;
use std::time::{Duration, Instant};
use vmux_ecs::PageOpenRequest;
use vmux_tool::catalog::Received;
use vmux_tool::state::{
    ToolCategory, ToolImportRequest, ToolItem, ToolProvider, ToolProviderMetadata, ToolStatus,
    ToolsSnapshot,
};
use vmux_tool::{ToolStore, ToolsManifest};

#[derive(Component)]
struct Captured(ToolsUiState);

fn capture(
    trigger: On<UiStateWrite<ToolsUiState>>,
    values: Query<&Captured>,
    mut commands: Commands,
) {
    let page = vmux_ecs::UiStateWriteOps(trigger.event()).webview();
    let previous = values.get(page).ok().map(|captured| captured.0.clone());
    let value = <ToolsUiState as vmux_api::UiState>::from_updates(
        previous,
        vec![vmux_ecs::UiStateWriteOps(trigger.event()).update().clone()],
    );
    commands.entity(page).insert(Captured(value));
}

pub(crate) struct Fixture {
    pub(crate) app: App,
    pub(crate) directory: tempfile::TempDir,
    pub(crate) store: ToolStore,
    pub(crate) registry: Entity,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = ToolStore::new(
            directory.path().join("config"),
            directory.path().join("home"),
        );
        vmux_tool::ToolsManifestOps(&ToolsManifest::default())
            .write_to(&vmux_tool::ToolStoreOps(&store).manifest_path())
            .unwrap();
        let mut app = App::new();
        app.world_mut()
            .spawn(vmux_tool::ToolProviderId(ToolProvider::new("npm")));
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            vmux_ecs::time::TimePlugin,
            vmux_tool::ToolRuntimePlugin,
            crate::McpRegistryPlugin,
            crate::host::ToolHostPlugin,
            vmux_tool::NpmToolPlugin,
        ))
        .add_observer(capture)
        .add_message::<PageOpenRequest>();
        let registry = app
            .world_mut()
            .spawn((
                Registry::default(),
                Catalog::default(),
                store.clone(),
                Sequence::default(),
            ))
            .id();
        app.world_mut().spawn((
            vmux_tool::NpmProvider,
            vmux_tool::ToolProviderId(ToolProvider::new("npm")),
            vmux_tool::ToolProviderBinding::new::<crate::Feature>(2),
            vmux_tool::observation::Handler,
            vmux_tool::observation::PackageProvider,
        ));
        let mut providers = Vec::new();
        for (id, title, brewfile) in [("npm", "NPM", false), ("homebrew", "Homebrew", true)] {
            providers.push(ToolProviderMetadata {
                provider: ToolProvider::new(id),
                title: title.into(),
                title_message_id: String::new(),
                route_title: title.into(),
                route_title_message_id: String::new(),
                short_label: title.into(),
                route: id.into(),
                rank: 0,
                thumbnails: false,
                apply: brewfile,
                brewfile,
            });
        }
        let mut items = Vec::new();
        for (id, name, status, managed) in [
            ("alpha", "Alpha", ToolStatus::Installed, true),
            ("beta", "beta", ToolStatus::Installed, false),
            ("zebra", "Zebra", ToolStatus::Outdated, false),
            ("gamma", "Gamma", ToolStatus::Available, true),
        ] {
            items.push(ToolItem {
                provider: ToolProvider::new("npm"),
                id: id.into(),
                name: name.into(),
                icon: None,
                version: None,
                detail: String::new(),
                status,
                managed,
                operations: Vec::new(),
            });
        }
        app.world_mut().trigger(Received {
            entity: registry,
            snapshot: ToolsSnapshot {
                loaded: true,
                providers,
                categories: vec![ToolCategory {
                    provider: ToolProvider::new("npm"),
                    items,
                }],
                ..Default::default()
            },
        });
        Self {
            app,
            directory,
            store,
            registry,
        }
    }

    pub(crate) fn page(&mut self, url: &str) -> Entity {
        let page = self
            .app
            .world_mut()
            .spawn(PageMetadata {
                url: url.into(),
                ..Default::default()
            })
            .id();
        self.app.world_mut().trigger(UiPageReady { page });
        self.app.update();
        page
    }

    pub(crate) fn state(&self, page: Entity) -> &ToolsUiState {
        &self
            .app
            .world()
            .get::<Captured>(page)
            .expect("typed page state was not published")
            .0
    }

    pub(crate) fn import(&mut self, page: Entity, name: &str) {
        let path = self.directory.path().join(format!("{name}.json"));
        std::fs::write(&path, format!("{{\"dependencies\":{{\"{name}\":\"1\"}}}}")).unwrap();
        self.app.world_mut().trigger(UiEvent {
            page,
            payload: ToolImportRequest {
                provider: ToolProvider::new("npm"),
                value: path.to_string_lossy().into_owned(),
            },
        });
    }

    pub(crate) fn drain(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.app.update();
            if self
                .app
                .world_mut()
                .query::<&Context>()
                .iter(self.app.world())
                .next()
                .is_none()
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "accepted Tool operation did not drain"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn canonical_items_determine_filter_order_and_independent_page_routes() {
    let mut fixture = Fixture::new();
    let first = fixture.page("vmux://tools/npm");
    let second = fixture.page("vmux://tools/homebrew");
    let names: Vec<_> = fixture.state(first).view.categories[0]
        .items
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    assert_eq!(names, ["Zebra", "Alpha", "beta", "Gamma"]);
    assert_eq!(fixture.state(first).view.visible_count, 4);
    assert!(fixture.state(second).view.show_brewfile);
    fixture.app.world_mut().trigger(UiEvent {
        page: first,
        payload: ToolsFilterRequest {
            query: "  BeTa  ".into(),
        },
    });
    fixture.app.update();
    assert_eq!(fixture.state(first).view.visible_count, 1);
    assert_eq!(fixture.state(first).view.categories[0].items[0].id, "beta");
    assert_eq!(fixture.state(second).view.query, "");
    fixture.app.world_mut().trigger(UiEvent {
        page: first,
        payload: ToolsNavigateRequest {
            url: "vmux://tools/homebrew".into(),
        },
    });
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<PageMetadata>(first).unwrap().url,
        "vmux://tools/homebrew"
    );
    assert_eq!(fixture.state(first).view.route, "homebrew");
    assert_eq!(fixture.state(first).view.query, "  BeTa  ");
    assert_eq!(fixture.state(second).view.route, "homebrew");
}

#[test]
fn catalog_items_cannot_be_selected_as_the_provider_for_a_page_import() {
    let mut fixture = Fixture::new();
    let page = fixture.page("vmux://tools/npm");
    fixture.import(page, "typescript");
    fixture.drain();
    let notice = fixture.state(page).notice.as_ref().unwrap();
    assert!(notice.success, "{}", notice.message);
    assert_eq!(
        ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
            .unwrap()
            .packages["npm"],
        ["typescript"]
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
}

#[test]
fn accepted_imports_publish_pending_and_notices_only_to_their_own_page() {
    let mut fixture = Fixture::new();
    let first = fixture.page("vmux://tools/npm");
    let second = fixture.page("vmux://tools/npm");
    let lease = vmux_tool::ToolStoreOps(&fixture.store).lease().unwrap();
    fixture.import(first, "first");
    fixture.import(second, "second");
    fixture.app.update();
    assert_eq!(fixture.state(first).pending.len(), 1);
    assert_eq!(fixture.state(second).pending.len(), 1);
    assert!(fixture.state(first).notice.is_none());
    drop(lease);
    fixture.drain();
    assert!(fixture.state(first).pending.is_empty());
    assert!(fixture.state(second).pending.is_empty());
    assert!(
        fixture.state(first).notice.as_ref().unwrap().success,
        "{}",
        fixture.state(first).notice.as_ref().unwrap().message
    );
    assert!(
        fixture.state(second).notice.as_ref().unwrap().success,
        "{}",
        fixture.state(second).notice.as_ref().unwrap().message
    );
    let manifest =
        ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    assert_eq!(
        manifest.packages.get("npm").cloned().unwrap_or_default(),
        ["first", "second"]
    );
}

#[test]
fn recreating_a_page_refuses_old_delivery_while_accepted_background_work_finishes() {
    let mut fixture = Fixture::new();
    let page = fixture.page("vmux://tools/npm");
    let lease = vmux_tool::ToolStoreOps(&fixture.store).lease().unwrap();
    fixture.import(page, "retained");
    fixture.app.update();
    assert_eq!(fixture.state(page).pending.len(), 1);
    fixture
        .app
        .world_mut()
        .get_mut::<PageMetadata>(page)
        .unwrap()
        .url = "https://example.test/".into();
    fixture.app.update();
    assert!(fixture.app.world().get::<State>(page).is_none());
    fixture
        .app
        .world_mut()
        .get_mut::<PageMetadata>(page)
        .unwrap()
        .url = "vmux://tools/npm".into();
    fixture.app.world_mut().trigger(UiPageReady { page });
    fixture.app.update();
    assert!(fixture.state(page).pending.is_empty());
    drop(lease);
    fixture.drain();
    assert_eq!(
        ToolsManifest::read(&vmux_tool::ToolStoreOps(&fixture.store).manifest_path())
            .unwrap()
            .packages["npm"],
        ["retained"]
    );
    assert!(fixture.state(page).notice.is_none());
}

#[test]
fn replacing_a_store_refuses_queued_io_and_clears_only_the_old_pending_projection() {
    let mut fixture = Fixture::new();
    let page = fixture.page("vmux://tools/npm");
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    let lease = vmux_tool::ToolStoreOps(&fixture.store).lease().unwrap();
    fixture.import(page, "refused");
    fixture.app.update();
    assert_eq!(fixture.state(page).pending.len(), 1);
    let replacement = ToolStore::new(
        fixture.directory.path().join("replacement"),
        vmux_tool::ToolStoreOps(&fixture.store).home(),
    );
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.registry)
        .insert(replacement.clone());
    fixture.drain();
    drop(lease);
    assert_eq!(
        std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
        before
    );
    assert!(
        !vmux_tool::ToolStoreOps(&replacement)
            .manifest_path()
            .exists()
    );
    assert!(fixture.state(page).pending.is_empty());
    assert!(fixture.state(page).notice.is_none());
}

#[test]
fn replacing_an_admitted_store_refuses_the_next_native_dispatch() {
    let mut fixture = Fixture::new();
    let page = fixture.page("vmux://tools/npm");
    let before = std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap();
    fixture.import(page, "refused");
    fixture.app.update();
    assert!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, (With<Context>, With<vmux_tool::ToolStoreTarget>)>()
            .iter(fixture.app.world())
            .next()
            .is_some()
    );
    let replacement = ToolStore::new(
        fixture.directory.path().join("replacement"),
        vmux_tool::ToolStoreOps(&fixture.store).home(),
    );
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.registry)
        .insert(replacement.clone());
    fixture.drain();
    assert_eq!(
        std::fs::read(vmux_tool::ToolStoreOps(&fixture.store).manifest_path()).unwrap(),
        before
    );
    assert!(
        !vmux_tool::ToolStoreOps(&replacement)
            .manifest_path()
            .exists()
    );
    assert!(fixture.state(page).pending.is_empty());
    assert!(fixture.state(page).notice.is_none());
}

#[test]
fn page_ready_starts_the_initial_scan_once_and_publishes_declared_providers() {
    let directory = tempfile::tempdir().unwrap();
    let store = ToolStore::new(
        directory.path().join("config"),
        directory.path().join("home"),
    );
    vmux_tool::ToolsManifestOps(&ToolsManifest::default())
        .write_to(&vmux_tool::ToolStoreOps(&store).manifest_path())
        .unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy::app::TaskPoolPlugin::default(),
        vmux_feature::manifest::FeaturePlugin::<vmux_tool::Feature>::default(),
        vmux_feature::manifest::FeaturePlugin::<crate::Feature>::default(),
        vmux_ecs::time::TimePlugin,
        vmux_tool::ToolRuntimePlugin,
        crate::McpRegistryPlugin,
        crate::host::ToolHostPlugin,
    ))
    .add_observer(capture)
    .add_message::<PageOpenRequest>();
    let registry = app
        .world_mut()
        .spawn((
            Registry::default(),
            Catalog::default(),
            store.clone(),
            ToolsManifest::default(),
            Sequence::default(),
        ))
        .id();
    let page = app
        .world_mut()
        .spawn(PageMetadata {
            url: "vmux://tools/acp".into(),
            ..Default::default()
        })
        .id();
    let lease = vmux_tool::ToolStoreOps(&store).lease().unwrap();
    app.world_mut().trigger(UiPageReady { page });
    app.update();
    let initial = &app.world().get::<Captured>(page).unwrap().0;
    let routes: Vec<_> = initial
        .snapshot
        .providers
        .iter()
        .map(|provider| provider.route.as_str())
        .collect();
    assert_eq!(routes, ["homebrew", "homebrew", "npm", "mcp", "dotfiles"]);
    assert!(!initial.snapshot.loaded);
    assert!(app.world().get::<Registry>(registry).unwrap().dirty);
    let generation = app.world().get::<Registry>(registry).unwrap().generation;
    drop(lease);
    app.update();
    let scan = app
        .world_mut()
        .query_filtered::<Entity, With<vmux_tool::tool_inventory::Scan>>()
        .single(app.world())
        .unwrap();
    app.world_mut().trigger(UiPageReady { page });
    app.update();
    assert_eq!(
        app.world().get::<Registry>(registry).unwrap().generation,
        generation
    );
    assert!(app.world().get_entity(scan).is_ok());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !app.world().get::<Captured>(page).unwrap().0.snapshot.loaded {
        app.update();
        assert!(
            Instant::now() < deadline,
            "initial tool scan did not finish"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    app.world_mut().trigger(UiPageReady { page });
    app.update();
    assert!(!app.world().get::<Registry>(registry).unwrap().dirty);
    assert!(
        app.world_mut()
            .query_filtered::<Entity, With<vmux_tool::tool_inventory::Scan>>()
            .iter(app.world())
            .next()
            .is_none()
    );
}

#[test]
fn mcp_draft_updates_project_into_ui_state_and_clear_on_register() {
    let mut fixture = Fixture::new();
    let page = fixture.page("vmux://tools/mcp/");
    assert_eq!(fixture.state(page).mcp_draft.transport, "http");
    assert!(fixture.state(page).mcp_draft.id.is_empty());

    fixture.app.world_mut().trigger(UiEvent {
        page,
        payload: McpDraftUpdateRequest {
            id: Some("my-mcp".into()),
            ..Default::default()
        },
    });
    fixture.app.world_mut().trigger(UiEvent {
        page,
        payload: McpDraftUpdateRequest {
            transport: Some("stdio".into()),
            target: Some("npx".into()),
            args: Some("-y @scope/mcp".into()),
            ..Default::default()
        },
    });
    fixture.app.update();
    let updated = &fixture.state(page).mcp_draft;
    assert_eq!(updated.id, "my-mcp");
    assert_eq!(updated.transport, "stdio");
    assert_eq!(updated.target, "npx");
    assert_eq!(updated.args, "-y @scope/mcp");

    fixture.app.world_mut().trigger(UiEvent {
        page,
        payload: vmux_tool::state::McpRegisterRequest {
            id: "my-mcp".into(),
            transport: "stdio".into(),
            target: "npx".into(),
            args: "-y @scope/mcp".into(),
            bearer_token_env_var: String::new(),
            oauth: false,
        },
    });
    fixture.app.update();
    let cleared = &fixture.state(page).mcp_draft;
    assert!(cleared.id.is_empty());
    assert!(cleared.target.is_empty());
    assert!(cleared.args.is_empty());
    assert_eq!(cleared.transport, "stdio");
}
