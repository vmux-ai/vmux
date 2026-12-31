use bevy_app::{App, Plugin};
use vmux_ecs::page::{HostedPage, PageManifestPlugin};

#[vmux_page::page(
    owner = crate::plugin::Feature,
    page = "tools",
    component = vmux_mcp::ui::Page,
    states = [
        vmux_api::address::PageAddressUiState,
        vmux_ui::theme::ThemeUiState,
        vmux_tool::state::ToolsUiState,
        vmux_api::extension::ExtensionsUiState,
        vmux_api::mcp::McpServersUiState
    ],
    subtree,
    takes = vmux_ecs::PageMetadata,
    reactive_takes
)]
pub(crate) struct ToolsPage;

pub(crate) struct ToolsPagePlugin;

impl Plugin for ToolsPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ToolsPage::plugin(),
            PageManifestPlugin::new(ToolsPage::manifest()).hosted(HostedPage::subtree(
                ToolsPage::url(),
                ToolsPage::page().title,
            )),
        ));
    }
}

#[cfg(test)]
mod tests {
    use bevy_app::App;
    use dioxus::prelude::*;
    use vmux_api::mcp::{McpServerEntry, McpServersUiState};
    use vmux_ecs::PageMetadata;
    use vmux_mcp::ui::Page;
    use vmux_page::{PageCatalog, PageComponent, PageDom, PageRegistration};
    use vmux_tool::state::ToolsUiState;
    use vmux_ui::hooks::use_ui_state;
    use vmux_ui::i18n::{TranslationValue, translate, translate_with};
    use vmux_ui::transport::HostBinding;

    use super::*;

    #[component]
    fn ReadyTools() -> Element {
        use_context_provider(HostBinding::default);
        let mut tools = use_ui_state::<ToolsUiState>().state;
        let mut connectors = use_ui_state::<McpServersUiState>().state;
        use_hook(move || {
            let mut state = ToolsUiState::default();
            state.snapshot.loaded = true;
            state.view.route = "connectors".into();
            tools.set(state);
            connectors.set(McpServersUiState {
                loaded: true,
                servers: vec![McpServerEntry {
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
        let mut app = App::new();
        app.add_plugins(ToolsPage::plugin());
        app.update();
        let entity = app
            .world_mut()
            .spawn(PageMetadata {
                url: "vmux://tools/connectors/github/setup".into(),
                ..Default::default()
            })
            .id();
        let registration = *app
            .world_mut()
            .query::<&PageRegistration>()
            .single(app.world())
            .unwrap();
        let instance = vmux_page::Instance::from((
            app.world().non_send::<PageCatalog>(),
            registration.id,
            app.world().entity(entity),
        ));
        let mut page = PageDom::from((ReadyTools as PageComponent, instance));
        let rendered = Vec::<u8>::from(&mut page);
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
}
