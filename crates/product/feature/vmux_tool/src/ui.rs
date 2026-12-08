#![allow(non_snake_case)]

use std::collections::BTreeSet;

use catalog::ToolManager;
use dioxus::prelude::*;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::extension::ExtensionsUiState;
use vmux_api::mcp::{McpServersRequest, McpServersUiState};
use vmux_ui::components::avatar::AgentThumbnail;
use vmux_ui::components::breadcrumb::BreadcrumbOption;
use vmux_ui::components::manager::{
    ManagerButtonVariant, ManagerList, ManagerPage, ManagerSidebarItem, ManagerThumbnail,
    ManagerView, WorkspaceLayout,
};
use vmux_ui::components::page_address::{PageBreadcrumbs, PageToolbar, ToolbarControl};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::LineIcon;
use vmux_ui::navigation::PageNavigation;

use crate::extension::ExtensionManager;
use crate::route::ToolRoute;
use crate::state::{
    ToolAdoptRequest, ToolApplyRequest, ToolForgetRequest, ToolImportRequest, ToolInstallRequest,
    ToolItem, ToolLinkRequest, ToolOpenRequest, ToolOperationKey, ToolOperationKind,
    ToolOperationNotice, ToolProvider, ToolProviderMetadata, ToolStatus, ToolUninstallRequest,
    ToolUnlinkRequest, ToolUpdateRequest, ToolsFilterRequest, ToolsUiState,
};

mod catalog;
mod sources;

#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::state::ToolsUiState, vmux_api::extension::ExtensionsUiState, vmux_api::mcp::McpServersUiState],
    subtree,
    takes = vmux_ecs::PageMetadata,
    reactive_takes
)]
pub struct ToolsPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    let mut manager_view = use_signal(ManagerView::default);
    let tools = use_ui_state::<ToolsUiState>().state;
    let extensions = use_ui_state::<ExtensionsUiState>().state;
    let connectors = use_ui_state::<McpServersUiState>().state;
    let state = tools();
    let extension_state = extensions();
    let connector_state = connectors();
    let route = if state.view.route.is_empty() {
        try_consume_context::<vmux_ecs::PageMetadata>()
            .and_then(|metadata| ToolRoute::from_metadata(&metadata))
            .unwrap_or_else(|| ToolRoute::named("acp"))
            .id()
            .to_string()
    } else {
        state.view.route.clone()
    };
    let title = ToolRouteOption::selected_label(&route, state.snapshot.providers.clone());
    use_effect(use_reactive!(|route| {
        if route == "connectors" {
            let _ = send(&McpServersRequest);
        }
    }));
    let setup = try_consume_context::<vmux_ecs::PageMetadata>()
        .and_then(|metadata| vmux_api::mcp::ConnectorSetupRoute::parse(&metadata.url));
    let mut toolbar = Vec::new();
    let populated = match route.as_str() {
        "connectors" => connector_state.loaded && !connector_state.servers.is_empty(),
        "extensions" => extension_state.loaded && !extension_state.visible.is_empty(),
        _ => state.snapshot.loaded && state.view.visible_count > 0,
    };
    if populated {
        toolbar.extend(ToolbarControl::view(
            manager_view(),
            translate("tools-view-list"),
            translate("tools-view-grid"),
            move |view| manager_view.set(view),
        ));
    }
    if route == "connectors" {
        toolbar.push(
            ToolbarControl::button(translate("common-refresh"), move |_| {
                let _ = send(&McpServersRequest);
            })
            .icon(LineIcon::RefreshCw),
        );
    } else if route != "extensions"
        && let Some(provider) = state.view.apply_provider.clone()
    {
        let pending = state.pending.contains(&ToolOperationKey::new(
            provider.clone(),
            ToolOperationKind::Apply,
            "",
        ));
        toolbar.push(
            ToolbarControl::button(translate("tools-apply"), move |_| {
                ToolOperationKind::Apply.send(provider.clone(), String::new(), String::new());
            })
            .disabled(pending),
        );
    }
    if let Some(setup) = setup {
        return rsx! { crate::connectors::Setup { id: setup.0, state: connector_state } };
    }
    rsx! {
        document::Title { "{title}" }
        ManagerPage {
            ToolsHeader { active: route.clone(), providers: state.snapshot.providers.clone() }
            WorkspaceLayout {
                search: rsx! { ToolsSearch { active: route.clone(), state: state.clone(), extensions: extension_state.clone() } },
                sidebar: rsx! { ToolsSidebar { active: route.clone(), state: state.clone(), extensions: extension_state.clone(), connectors: connector_state.clone() } },
                toolbar: rsx! { if !toolbar.is_empty() { PageToolbar { controls: toolbar } } },
                if route == "extensions" {
                    ExtensionManager { state: extension_state, view: manager_view() }
                } else if route == "connectors" {
                    ManagerList {
                        crate::connectors::Accounts { state: connector_state, query: state.view.query.clone(), view: manager_view() }
                    }
                } else {
                    ToolManager { state, manager_view }
                }
            }
        }
    }
}

impl ToolProviderMetadata {
    pub(super) fn localized_title(&self) -> String {
        if self.title_message_id.is_empty() {
            self.title.clone()
        } else {
            translate(&self.title_message_id)
        }
    }

    fn localized_route_title(&self) -> String {
        if self.route_title_message_id.is_empty() {
            self.route_title.clone()
        } else {
            translate(&self.route_title_message_id)
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct ToolSelection {
    provider: ToolProvider,
    id: String,
}

impl ToolSelection {
    pub(super) fn of(item: &ToolItem) -> Self {
        Self {
            provider: item.provider.clone(),
            id: item.id.clone(),
        }
    }

    pub(super) fn matches(&self, item: &ToolItem) -> bool {
        self.provider == item.provider && self.id == item.id
    }
}

impl ToolItem {
    pub(super) fn installed(&self) -> bool {
        matches!(self.status, ToolStatus::Installed | ToolStatus::Outdated)
    }

    pub(super) fn installable(&self) -> bool {
        self.operations.contains(&ToolOperationKind::Install)
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct ToolEntry {
    pub(super) item: ToolItem,
    pub(super) provider: ToolProviderMetadata,
}

#[derive(Clone, PartialEq)]
struct ToolRouteOption {
    id: String,
    label: String,
    url: String,
    icon: vmux_api::BuiltinIcon,
}

impl From<ToolRouteOption> for BreadcrumbOption {
    fn from(option: ToolRouteOption) -> Self {
        Self {
            label: option.label,
            value: option.url,
            identity_seed: String::new(),
            icon_url: String::new(),
            icon: Some(option.icon),
        }
    }
}

impl ToolRouteOption {
    fn fallback(id: String) -> Self {
        let label_key = match id.as_str() {
            "acp" => "tools-provider-acp-agents",
            "lsp" => "tools-provider-lsp-servers",
            "homebrew" => "tools-homebrew",
            "npm" => "tools-provider-npm",
            "mcp" => "tools-provider-mcp-servers",
            "dotfiles" => "tools-provider-dotfiles",
            "extensions" => "extensions-title",
            "connectors" => "connectors-title",
            _ => "tools-title",
        };
        Self {
            label: translate(label_key),
            url: ToolRoute::named(id.clone()).url(),
            icon: Self::icon(&id),
            id,
        }
    }

    fn count(&self, snapshot: &crate::state::ToolsSnapshot) -> usize {
        let mut count = 0;
        for category in &snapshot.categories {
            if snapshot
                .provider(&category.provider)
                .is_some_and(|provider| provider.route == self.id)
            {
                count += category.items.len();
            }
        }
        count
    }

    fn icon(route: &str) -> vmux_api::BuiltinIcon {
        match route {
            "acp" => vmux_api::BuiltinIcon::Acp,
            "lsp" => vmux_api::BuiltinIcon::Server,
            "homebrew" => vmux_api::BuiltinIcon::Homebrew,
            "npm" => vmux_api::BuiltinIcon::Npm,
            "mcp" => vmux_api::BuiltinIcon::Mcp,
            "dotfiles" => vmux_api::BuiltinIcon::Files,
            "extensions" => vmux_api::BuiltinIcon::Puzzle,
            _ => vmux_api::BuiltinIcon::Toolbox,
        }
    }

    fn all(providers: Vec<ToolProviderMetadata>) -> Vec<Self> {
        let mut options = Vec::new();
        let mut seen = BTreeSet::new();
        for provider in providers {
            if provider.route.is_empty() || !seen.insert(provider.route.clone()) {
                continue;
            }
            let route = ToolRoute::named(provider.route.clone());
            let label = provider.localized_route_title();
            let icon = Self::icon(&provider.route);
            options.push(Self {
                id: provider.route,
                label,
                url: route.url(),
                icon,
            });
        }
        if seen.insert("connectors".to_string()) {
            options.push(Self::fallback("connectors".to_string()));
        }
        options.push(Self {
            id: "extensions".to_string(),
            label: translate("extensions-title"),
            url: crate::EXTENSIONS_URL.to_string(),
            icon: Self::icon("extensions"),
        });
        options.sort_by(|left, right| {
            left.label
                .to_ascii_lowercase()
                .cmp(&right.label.to_ascii_lowercase())
        });
        options
    }

    fn selected_label(active: &str, providers: Vec<ToolProviderMetadata>) -> String {
        Self::all(providers)
            .into_iter()
            .find(|option| option.id == active)
            .map(|option| option.label)
            .unwrap_or_else(|| Self::fallback(active.to_string()).label)
    }
}

struct ToolsAddress<'a>(&'a str, Vec<ToolProviderMetadata>);

impl ToolsAddress<'_> {
    fn build(self) -> PageAddress {
        let options = ToolRouteOption::all(self.1);
        let selected = options
            .iter()
            .find(|option| option.id == self.0)
            .cloned()
            .unwrap_or_else(|| ToolRouteOption::fallback(self.0.to_string()));
        PageAddress {
            current: AddressOption {
                label_key: "tools-title".into(),
                icon: Some(vmux_api::BuiltinIcon::Toolbox),
                intent: Some(AddressIntent::Navigate {
                    url: crate::ToolPlugin::url().to_string(),
                }),
                ..Default::default()
            },
            fixed: vec![AddressCrumb {
                entry: BreadcrumbOption::from(selected).address(),
                options: options
                    .into_iter()
                    .map(|option| BreadcrumbOption::from(option).address())
                    .collect(),
                active: true,
                ..Default::default()
            }],
            ..Default::default()
        }
    }
}

#[component]
fn ToolsHeader(active: String, providers: Vec<ToolProviderMetadata>) -> Element {
    rsx! { PageBreadcrumbs { state: ToolsAddress(&active, providers).build() } }
}

#[component]
fn ToolsSearch(active: String, state: ToolsUiState, extensions: ExtensionsUiState) -> Element {
    let extension_search = active == "extensions";
    let query = if extension_search {
        extensions.query.clone()
    } else {
        state.view.query.clone()
    };
    let browse_query = query.clone();
    rsx! {
        vmux_ui::components::manager::ManagerSearchRow {
            vmux_ui::components::manager::ManagerSearch {
                value: query,
                placeholder: if extension_search { translate("extensions-search") } else { translate("tools-search") },
                onsearch: move |query| {
                    if extension_search {
                        let _ = send(&vmux_api::extension::ExtFilterRequest { query });
                    } else {
                        let _ = send(&ToolsFilterRequest { query });
                    }
                },
                onkeydown: Some(EventHandler::new(move |event: KeyboardEvent| {
                    if extension_search && event.key() == Key::Enter && !browse_query.trim().is_empty() {
                        let _ = send(&vmux_api::extension::ExtBrowseStoreRequest { query: browse_query.clone() });
                    }
                })),
            }
        }
    }
}

#[component]
fn ToolsSidebar(
    active: String,
    state: ToolsUiState,
    extensions: ExtensionsUiState,
    connectors: McpServersUiState,
) -> Element {
    let options = ToolRouteOption::all(state.snapshot.providers.clone());
    rsx! {
        nav { class: "flex flex-col gap-0.5",
            for option in options {
                ManagerSidebarItem {
                    key: "{option.id}",
                    label: option.label.clone(), selected: option.id == active,
                    count: match option.id.as_str() {
                        "extensions" => extensions.extensions.len(),
                        "connectors" => connectors.servers.len(),
                        _ => option.count(&state.snapshot),
                    },
                    builtin_icon: Some(option.icon),
                    onclick: move |event| PageNavigation::click(option.url.clone(), &event),
                }
            }
        }
    }
}

#[component]
pub(super) fn ToolThumbnail(
    item: ToolItem,
    provider: ToolProviderMetadata,
    class: String,
) -> Element {
    if provider.provider.is("acp") {
        return rsx! {
            AgentThumbnail {
                src: item.icon,
                seed: item.id,
                background: String::new(),
                alt: item.name,
                class,
            }
        };
    }
    rsx! {
        ManagerThumbnail { src: item.icon, fallback: provider.short_label }
    }
}

impl ToolOperationKind {
    pub(super) fn send(self, provider: ToolProvider, id: String, value: String) {
        let _ = match self {
            Self::Install => send(&ToolInstallRequest { provider, id }),
            Self::Update => send(&ToolUpdateRequest { provider, id }),
            Self::Uninstall => send(&ToolUninstallRequest { provider, id }),
            Self::Forget => send(&ToolForgetRequest { provider, id }),
            Self::Adopt => send(&ToolAdoptRequest {
                provider,
                id,
                value,
            }),
            Self::Link => send(&ToolLinkRequest { provider, id }),
            Self::Unlink => send(&ToolUnlinkRequest { provider, id }),
            Self::Apply => send(&ToolApplyRequest { provider }),
            Self::Import => send(&ToolImportRequest { provider, value }),
        };
    }

    pub(super) fn label(self) -> String {
        translate(match self {
            Self::Install => "common-install",
            Self::Update => "common-update",
            Self::Uninstall => "common-uninstall",
            Self::Forget => "tools-forget",
            Self::Adopt => "tools-manage",
            Self::Link => "tools-link",
            Self::Unlink => "tools-unlink",
            Self::Apply => "tools-apply",
            Self::Import => "tools-import",
        })
    }

    pub(super) fn variant(self) -> ManagerButtonVariant {
        match self {
            Self::Install | Self::Link => ManagerButtonVariant::Primary,
            Self::Uninstall | Self::Forget | Self::Unlink => ManagerButtonVariant::Danger,
            _ => ManagerButtonVariant::Secondary,
        }
    }
}

impl ToolStatus {
    pub(super) fn label(self) -> String {
        translate(match self {
            Self::Available => "tools-status-available",
            Self::Installed => "common-installed",
            Self::Outdated => "lsp-status-outdated",
            Self::Missing => "tools-status-missing",
            Self::Conflict => "tools-status-conflict",
            Self::Failed => "common-failed",
        })
    }

    pub(super) fn dot_class(self) -> &'static str {
        match self {
            Self::Installed => "bg-success",
            Self::Outdated => "bg-warning",
            Self::Conflict | Self::Failed => "bg-rose-500",
            Self::Missing => "bg-muted-foreground/40",
            Self::Available => "bg-primary/70",
        }
    }
}

impl ToolOperationNotice {
    pub(super) fn result_message(&self) -> String {
        let id = self.operation.item_id.as_str();
        match self.operation.kind {
            ToolOperationKind::Apply => translate("tools-result-applied"),
            ToolOperationKind::Import => translate("tools-result-imported"),
            kind => translate_with(
                match kind {
                    ToolOperationKind::Install => "tools-result-installed",
                    ToolOperationKind::Update => "tools-result-updated",
                    ToolOperationKind::Uninstall => "tools-result-uninstalled",
                    ToolOperationKind::Forget => "tools-result-forgotten",
                    ToolOperationKind::Adopt => "tools-result-managed",
                    ToolOperationKind::Link => "tools-result-linked",
                    ToolOperationKind::Unlink => "tools-result-unlinked",
                    ToolOperationKind::Apply | ToolOperationKind::Import => unreachable!(),
                },
                &[("name", TranslationValue::String(id))],
            ),
        }
    }
}

impl ToolOpenRequest {
    pub(super) fn send_path(path: String) {
        let _ = send(&Self { path });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use vmux_ui::hooks::EventListenerError;
    use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

    struct Host;

    impl PageHost for Host {
        fn send(&self, _: &str, _: &[u8]) -> Result<(), EventListenerError> {
            Ok(())
        }

        fn listen(&self, _: &str, _: BytesListener) -> Result<(), EventListenerError> {
            Ok(())
        }
    }

    #[component]
    fn ReadyTools() -> Element {
        use_context_provider(|| HostBinding(Rc::new(Host)));
        let mut tools = use_ui_state::<ToolsUiState>().state;
        let mut connectors = use_ui_state::<McpServersUiState>().state;
        use_hook(move || {
            let mut state = ToolsUiState::default();
            state.snapshot.loaded = true;
            state.view.route = "connectors".into();
            tools.set(state);
            connectors.set(McpServersUiState {
                loaded: true,
                servers: vec![vmux_api::mcp::McpServerEntry {
                    id: "github".into(),
                    name: "GitHub".into(),
                    ..Default::default()
                }],
                ..Default::default()
            });
        });
        rsx! { Page {} }
    }

    #[test]
    fn opening_the_registered_setup_url_renders_a_conversation_instead_of_the_tools_list() {
        let mut app = bevy_app::App::new();
        app.add_plugins(ToolsPage::plugin());
        app.update();
        let entity = app
            .world_mut()
            .spawn(vmux_ecs::PageMetadata {
                url: "vmux://tools/connectors/github/setup".into(),
                ..Default::default()
            })
            .id();
        let registration = *app
            .world_mut()
            .query::<&vmux_page::PageRegistration>()
            .single(app.world())
            .unwrap();
        let mut page = vmux_page::PageDom::mount(
            ReadyTools,
            vmux_page::PageRegistrationOps(registration).instance(app.world().entity(entity)),
        );
        let rendered = page.rebuild();
        let intro = translate_with(
            "connectors-setup-intro",
            &[("service", TranslationValue::String("GitHub"))],
        );
        assert!(
            rendered
                .windows(intro.len())
                .any(|bytes| bytes == intro.as_bytes()),
            "the setup conversation must render for the registered URL"
        );
        let description = translate("connectors-description");
        assert!(
            !rendered
                .windows(description.len())
                .any(|bytes| bytes == description.as_bytes()),
            "setup must not render a duplicate connector list"
        );
    }

    #[test]
    fn tool_breadcrumbs_keep_the_page_root_and_navigate_to_the_selected_category() {
        let address = ToolsAddress("acp", Vec::new()).build();
        assert_eq!(
            address.current.intent,
            Some(AddressIntent::Navigate {
                url: "vmux://tools/".into()
            })
        );
        assert_eq!(
            address.fixed[0].entry.intent,
            Some(AddressIntent::Navigate {
                url: "vmux://tools/acp".into()
            })
        );
        assert_eq!(
            address.fixed[0].entry.label,
            translate("tools-provider-acp-agents")
        );
        assert_eq!(
            address.fixed[0].entry.icon,
            Some(vmux_api::BuiltinIcon::Acp)
        );
        assert!(address.fixed[0].entry.icon_url.is_empty());
        let extensions = ToolsAddress("extensions", Vec::new()).build();
        assert_eq!(
            extensions.fixed[0].entry.intent,
            Some(AddressIntent::Navigate {
                url: "vmux://tools/extensions".into()
            })
        );
        for (route, expected) in [
            ("acp", vmux_api::BuiltinIcon::Acp),
            ("dotfiles", vmux_api::BuiltinIcon::Files),
            ("extensions", vmux_api::BuiltinIcon::Puzzle),
            ("homebrew", vmux_api::BuiltinIcon::Homebrew),
            ("lsp", vmux_api::BuiltinIcon::Server),
            ("mcp", vmux_api::BuiltinIcon::Mcp),
            ("npm", vmux_api::BuiltinIcon::Npm),
        ] {
            let entry = ToolsAddress(route, Vec::new()).build().fixed[0]
                .entry
                .clone();
            assert_eq!(entry.icon, Some(expected), "route {route}");
            assert!(entry.icon_url.is_empty(), "route {route}");
        }
        let connectors = ToolsAddress("connectors", Vec::new()).build();
        assert_eq!(connectors.current.intent, address.current.intent);
        assert_eq!(
            connectors.fixed[0].entry.intent,
            Some(AddressIntent::Navigate {
                url: "vmux://tools/connectors".into()
            })
        );
        assert_eq!(
            connectors.fixed[0].entry.label,
            translate("connectors-title")
        );
        let options = ToolRouteOption::all(Vec::new());
        assert_eq!(
            options
                .iter()
                .map(|option| option.id.as_str())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from(["connectors", "extensions"])
        );
    }

    #[test]
    fn tool_routes_are_data_driven() {
        assert_eq!(
            ToolRoute::parse("vmux://tools/").unwrap_or_default().id(),
            "acp"
        );
        assert_eq!(
            ToolRoute::parse("vmux://tools/acp")
                .unwrap_or_default()
                .id(),
            "acp"
        );
        assert_eq!(
            ToolRoute::parse("vmux://tools/lsp/")
                .unwrap_or_default()
                .id(),
            "lsp"
        );
    }
}
