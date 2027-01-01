#![allow(non_snake_case)]

use std::collections::BTreeSet;

use catalog::ToolManager;
use dioxus::prelude::*;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::extension::{ExtBrowseStoreRequest, ExtFilterRequest, ExtensionsUiState};
use vmux_api::mcp::{ConnectorSetupRoute, McpServersRequest, McpServersUiState};
use vmux_api::{BuiltinIcon, VmuxRoute};
use vmux_ecs::PageMetadata;
use vmux_tool::EXTENSIONS_ROUTE;
use vmux_tool::state::{
    ApplyRequest, Item, OperationKey, OperationKind, ProviderMetadata, ToolsFilterRequest,
    ToolsUiState, ToolsViewModeRequest,
};
use vmux_ui::components::avatar::ProviderThumbnail;
use vmux_ui::components::breadcrumb::BreadcrumbOption;
use vmux_ui::components::manager::{
    ManagerList, ManagerPage, ManagerSearch, ManagerSearchRow, ManagerSidebarItem,
    ManagerThumbnail, ManagerView, WorkspaceLayout,
};
use vmux_ui::components::page_address::{
    PageBreadcrumbs, PageToolbar, ToolbarControl, ToolbarViewControls,
};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::LineIcon;
use vmux_ui::navigation::PageNavigation;

use crate::connectors::{Accounts, Setup};
use crate::extension::ExtensionManager;
use crate::route::ToolRoute;

mod catalog;
mod sources;

#[component]
pub fn Page() -> Element {
    use_theme();
    let tools = use_ui_state::<ToolsUiState>().state;
    let extensions = use_ui_state::<ExtensionsUiState>().state;
    let connectors = use_ui_state::<McpServersUiState>().state;
    let state = tools();
    let manager_view = if state.grid_view {
        ManagerView::Grid
    } else {
        ManagerView::List
    };
    let extension_state = extensions();
    let connector_state = connectors();
    let route = if state.view.route.is_empty() {
        try_consume_context::<PageMetadata>()
            .and_then(|metadata| ToolRoute::try_from(metadata.url.as_str()).ok())
            .map(|parsed| parsed.as_ref().to_string())
            .unwrap_or_else(|| "acp".to_string())
    } else {
        state.view.route.clone()
    };
    let title = ToolRouteOptions::from(state.snapshot.providers.clone())
        .0
        .into_iter()
        .find(|option| option.id == route)
        .map(|option| option.label)
        .unwrap_or_else(|| ToolRouteOption::from(FallbackToolRoute(route.clone())).label);
    use_effect(use_reactive!(|route| {
        if route == "connectors" {
            let _ = send(&McpServersRequest);
        }
    }));
    let setup = try_consume_context::<PageMetadata>()
        .and_then(|metadata| ConnectorSetupRoute::try_from(metadata.url.as_str()).ok());
    let mut toolbar = Vec::new();
    let populated = match route.as_str() {
        "connectors" => connector_state.loaded && !connector_state.servers.is_empty(),
        "extensions" => extension_state.loaded && !extension_state.visible.is_empty(),
        _ => state.snapshot.loaded && state.view.visible_count > 0,
    };
    if populated {
        toolbar.extend(
            ToolbarViewControls::from((
                manager_view,
                translate("tools-view-list"),
                translate("tools-view-grid"),
                move |view| {
                    let _ = send(&ToolsViewModeRequest {
                        grid: view == ManagerView::Grid,
                    });
                },
            ))
            .0,
        );
    }
    if route == "connectors" {
        toolbar.push(ToolbarControl {
            icon: Some(LineIcon::RefreshCw),
            ..ToolbarControl::from((translate("common-refresh"), move |_| {
                let _ = send(&McpServersRequest);
            }))
        });
    } else if route != "extensions"
        && let Some(provider) = state.view.apply_provider.clone()
    {
        let pending = state.pending.contains(&OperationKey {
            provider: provider.clone(),
            kind: OperationKind::Apply,
            item_id: String::new(),
        });
        toolbar.push(ToolbarControl {
            disabled: pending,
            ..ToolbarControl::from((translate("tools-apply"), move |_| {
                let _ = send(&ApplyRequest {
                    provider: provider.clone(),
                });
            }))
        });
    }
    if let Some(setup) = setup {
        return rsx! { Setup { id: setup.0, state: connector_state } };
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
                    ExtensionManager {
                        state: extension_state,
                        view: manager_view,
                        confirm_id: state.confirm_extension.clone(),
                    }
                } else if route == "connectors" {
                    ManagerList {
                        Accounts { state: connector_state, query: state.view.query.clone(), view: manager_view }
                    }
                } else {
                    ToolManager { state, view: manager_view }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct ToolEntry {
    pub(super) item: Item,
    pub(super) provider: ProviderMetadata,
}

#[derive(Clone, PartialEq)]
struct ToolRouteOption {
    id: String,
    label: String,
    url: String,
    icon: BuiltinIcon,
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

struct FallbackToolRoute(String);

struct RouteIcon<'a>(&'a str);

impl From<RouteIcon<'_>> for BuiltinIcon {
    fn from(route: RouteIcon<'_>) -> Self {
        match route.0 {
            "acp" => Self::Acp,
            "lsp" => Self::Server,
            "homebrew" => Self::Homebrew,
            "npm" => Self::Npm,
            "mcp" => Self::Mcp,
            "dotfiles" => Self::Files,
            "extensions" => Self::Puzzle,
            _ => Self::Toolbox,
        }
    }
}

impl From<FallbackToolRoute> for ToolRouteOption {
    fn from(route: FallbackToolRoute) -> Self {
        let id = route.0;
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
        let icon = BuiltinIcon::from(RouteIcon(&id));
        let url = format!("{}{id}", VmuxRoute::TOOLS_ROOT);
        Self {
            label: translate(label_key),
            url,
            icon,
            id,
        }
    }
}

struct ToolRouteOptions(Vec<ToolRouteOption>);

impl From<Vec<ProviderMetadata>> for ToolRouteOptions {
    fn from(providers: Vec<ProviderMetadata>) -> Self {
        let mut options = Vec::new();
        let mut seen = BTreeSet::new();
        for provider in providers {
            if provider.route.is_empty() || !seen.insert(provider.route.clone()) {
                continue;
            }
            let url = format!("{}{}", VmuxRoute::TOOLS_ROOT, provider.route);
            let label = if provider.route_title_message_id.is_empty() {
                provider.route_title
            } else {
                translate(&provider.route_title_message_id)
            };
            let icon = BuiltinIcon::from(RouteIcon(&provider.route));
            options.push(ToolRouteOption {
                id: provider.route,
                label,
                url,
                icon,
            });
        }
        if seen.insert("connectors".to_string()) {
            options.push(ToolRouteOption::from(FallbackToolRoute(
                "connectors".to_string(),
            )));
        }
        options.push(ToolRouteOption {
            id: "extensions".to_string(),
            label: translate("extensions-title"),
            url: format!("{}{}", VmuxRoute::TOOLS_ROOT, EXTENSIONS_ROUTE),
            icon: BuiltinIcon::from(RouteIcon("extensions")),
        });
        options.sort_by(|left, right| {
            left.label
                .to_ascii_lowercase()
                .cmp(&right.label.to_ascii_lowercase())
        });
        Self(options)
    }
}

struct ToolsAddress<'a>(&'a str, Vec<ProviderMetadata>);

impl From<ToolsAddress<'_>> for PageAddress {
    fn from(address: ToolsAddress<'_>) -> Self {
        let options = ToolRouteOptions::from(address.1).0;
        let selected = options
            .iter()
            .find(|option| option.id == address.0)
            .cloned()
            .unwrap_or_else(|| ToolRouteOption::from(FallbackToolRoute(address.0.to_string())));
        Self {
            current: AddressOption {
                label_key: "tools-title".into(),
                icon: Some(BuiltinIcon::Toolbox),
                intent: Some(AddressIntent::Navigate {
                    url: VmuxRoute::TOOLS_ROOT.to_string(),
                }),
                ..Default::default()
            },
            fixed: vec![AddressCrumb {
                entry: AddressOption::from(BreadcrumbOption::from(selected)),
                options: options
                    .into_iter()
                    .map(|option| AddressOption::from(BreadcrumbOption::from(option)))
                    .collect(),
                active: true,
                ..Default::default()
            }],
            ..Default::default()
        }
    }
}

#[component]
fn ToolsHeader(active: String, providers: Vec<ProviderMetadata>) -> Element {
    rsx! { PageBreadcrumbs { state: PageAddress::from(ToolsAddress(&active, providers)) } }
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
        ManagerSearchRow {
            ManagerSearch {
                value: query,
                placeholder: if extension_search { translate("extensions-search") } else { translate("tools-search") },
                onsearch: move |query| {
                    if extension_search {
                        let _ = send(&ExtFilterRequest { query });
                    } else {
                        let _ = send(&ToolsFilterRequest { query });
                    }
                },
                onkeydown: Some(EventHandler::new(move |event: KeyboardEvent| {
                    if extension_search && event.key() == Key::Enter && !browse_query.trim().is_empty() {
                        let _ = send(&ExtBrowseStoreRequest { query: browse_query.clone() });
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
    let options = ToolRouteOptions::from(state.snapshot.providers.clone()).0;
    rsx! {
        nav { class: "flex flex-col gap-0.5",
            for option in options {
                ManagerSidebarItem {
                    key: "{option.id}",
                    label: option.label.clone(), selected: option.id == active,
                    count: match option.id.as_str() {
                        "extensions" => extensions.extensions.len(),
                        "connectors" => connectors.servers.len(),
                        route_id => state
                            .snapshot
                            .categories
                            .iter()
                            .filter(|category| {
                                state
                                    .snapshot
                                    .providers
                                    .iter()
                                    .find(|provider| provider.provider == category.provider)
                                    .is_some_and(|provider| provider.route == route_id)
                            })
                            .map(|category| category.items.len())
                            .sum(),
                    },
                    builtin_icon: Some(option.icon),
                    onclick: move |event| {
                        let () = PageNavigation::from((option.url.clone(), &event)).into();
                    },
                }
            }
        }
    }
}

#[component]
pub(super) fn ToolThumbnail(item: Item, provider: ProviderMetadata, class: String) -> Element {
    if provider.provider.0 == "acp" {
        return rsx! {
            ProviderThumbnail {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_breadcrumbs_keep_the_page_root_and_navigate_to_the_selected_category() {
        let address = PageAddress::from(ToolsAddress("acp", Vec::new()));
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
        assert_eq!(address.fixed[0].entry.icon, Some(BuiltinIcon::Acp));
        assert!(address.fixed[0].entry.icon_url.is_empty());
        let extensions = PageAddress::from(ToolsAddress("extensions", Vec::new()));
        assert_eq!(
            extensions.fixed[0].entry.intent,
            Some(AddressIntent::Navigate {
                url: "vmux://tools/extensions".into()
            })
        );
        for (route, expected) in [
            ("acp", BuiltinIcon::Acp),
            ("dotfiles", BuiltinIcon::Files),
            ("extensions", BuiltinIcon::Puzzle),
            ("homebrew", BuiltinIcon::Homebrew),
            ("lsp", BuiltinIcon::Server),
            ("mcp", BuiltinIcon::Mcp),
            ("npm", BuiltinIcon::Npm),
        ] {
            let entry = PageAddress::from(ToolsAddress(route, Vec::new())).fixed[0]
                .entry
                .clone();
            assert_eq!(entry.icon, Some(expected), "route {route}");
            assert!(entry.icon_url.is_empty(), "route {route}");
        }
        let connectors = PageAddress::from(ToolsAddress("connectors", Vec::new()));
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
        let options = ToolRouteOptions::from(Vec::new()).0;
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
            ToolRoute::try_from("vmux://tools/")
                .unwrap_or_default()
                .as_ref(),
            "acp"
        );
        assert_eq!(
            ToolRoute::try_from("vmux://tools/acp")
                .unwrap_or_default()
                .as_ref(),
            "acp"
        );
        assert_eq!(
            ToolRoute::try_from("vmux://tools/lsp/")
                .unwrap_or_default()
                .as_ref(),
            "lsp"
        );
    }
}
