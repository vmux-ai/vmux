use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use vmux_api::VmuxRoute;
use vmux_api::command_bar::{
    InvokeRequest, OpenRequest as CommandBarPageOpenRequest, SearchEngine,
};
use vmux_api::open_target::{OpenTarget, PaneDirection};
use vmux_command::{
    ClaimedUrls, CommandBarDismiss, CommandBarWorkspaceSnapshot, CommandInvocation,
    ContributedCommand, ContributedPages, ReadCommandRequests, ResolvedLocale,
};
use vmux_ecs::PageMetadata;
use vmux_ecs::launcher::{HostsLauncher, InlineTransitionRequested};
use vmux_ecs::terminal::{TerminalSpawnRequest, TerminalSpawnTarget};
use vmux_feature::manifest::FeatureManifest;
use vmux_setting::SearchEngineSetting;
use vmux_ui::i18n::{Locale, TranslationValue};

pub(super) struct CommandBarInputPlugin;

impl Plugin for CommandBarInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenPageTarget>()
            .add_plugins(vmux_ecs::UiIpcEventPlugin::<(
                CommandBarPageOpenRequest,
                InvokeRequest,
            )>::default())
            .add_observer(open)
            .add_observer(invoke)
            .add_systems(Update, dispatch_open_target.before(ReadCommandRequests));
    }
}

#[derive(Message, Clone)]
struct OpenPageTarget {
    caller: Entity,
    target: Option<OpenTarget>,
    url: String,
}

fn dispatch_open_target(
    mut requests: MessageReader<OpenPageTarget>,
    mut command_invocations: MessageWriter<CommandInvocation>,
) {
    for request in requests.read() {
        let (id, arguments) = match request.target {
            Some(OpenTarget::InPlace) | None => {
                ("open_in_place", serde_json::json!({ "url": request.url }))
            }
            Some(OpenTarget::InNewStack) => (
                "open_in_new_stack",
                serde_json::json!({ "url": request.url }),
            ),
            Some(OpenTarget::InPane {
                direction,
                target,
                mode,
            }) => (
                match direction {
                    PaneDirection::Top => "open_in_pane_top",
                    PaneDirection::Right => "open_in_pane_right",
                    PaneDirection::Bottom => "open_in_pane_bottom",
                    PaneDirection::Left => "open_in_pane_left",
                },
                serde_json::json!({ "url": request.url, "target": target, "mode": mode }),
            ),
            Some(OpenTarget::InNewTab) => {
                ("open_in_new_tab", serde_json::json!({ "url": request.url }))
            }
            Some(OpenTarget::InNewSpace) => (
                "open_in_new_space",
                serde_json::json!({ "url": request.url }),
            ),
        };
        command_invocations
            .write(CommandInvocation::new(request.caller, id).with_arguments(arguments));
    }
}

struct OpenPageTargetOps<'a>(#[allow(dead_code)] &'a OpenPageTarget);

impl OpenPageTargetOps<'_> {
    fn resolve_explicit_path(value: &str) -> Option<std::path::PathBuf> {
        let trimmed = value.trim();
        let home = std::env::var("HOME").ok().map(std::path::PathBuf::from);
        if trimmed == "~" {
            return home;
        }
        if let Some(rest) = trimmed.strip_prefix("~/") {
            return home.map(|home| home.join(rest));
        }
        if trimmed.starts_with('/') || trimmed.starts_with("./") || trimmed.starts_with("../") {
            return Some(std::path::PathBuf::from(trimmed));
        }
        None
    }

    fn expanded_file_url(value: &str) -> String {
        let Some(path) = value.strip_prefix("file://") else {
            return value.to_string();
        };
        if path != "~" && !path.starts_with("~/") {
            return value.to_string();
        }
        match Self::resolve_explicit_path(path) {
            Some(expanded) => format!("file://{}", expanded.display()),
            None => value.to_string(),
        }
    }

    fn normalize_url(value: &str, search_engine: Option<&SearchEngine>) -> String {
        let value = value.trim();
        let query = vmux_path::NavigationText::new(value);
        if query.is_data_uri() || (value.contains("://") && query.looks_like_url()) {
            value.to_string()
        } else if query.looks_like_url() {
            let before_slash = value.split('/').next().unwrap_or(value);
            if vmux_path::NavigationText::is_loopback_host(before_slash) {
                format!("http://{value}")
            } else {
                format!("https://{value}")
            }
        } else if let Some(search_engine) = search_engine {
            search_engine.query_url(value)
        } else {
            value.to_string()
        }
    }
}

#[derive(SystemParam)]
struct SearchEngines<'w, 's> {
    manifests: Query<'w, 's, &'static FeatureManifest>,
}

impl SearchEngines<'_, '_> {
    fn resolve(&self, id: &str) -> Option<SearchEngine> {
        for manifest in &self.manifests {
            for engine in &manifest.search_engines {
                if engine.id != id {
                    continue;
                }
                return Some(SearchEngine {
                    id: engine.id.clone(),
                    name: engine.name.clone(),
                    hosts: engine.hosts.clone(),
                    query_url: engine.query_url.clone(),
                });
            }
        }
        None
    }
}

fn open(
    trigger: On<vmux_ecs::UiEvent<CommandBarPageOpenRequest>>,
    search_engine: Option<Single<&SearchEngineSetting>>,
    search_engines: SearchEngines,
    child_of: Query<&ChildOf>,
    launcher_hosts: Query<(), With<HostsLauncher>>,
    claimed_urls: ClaimedUrls,
    workspace: Single<&CommandBarWorkspaceSnapshot>,
    locale: Option<Res<ResolvedLocale>>,
    mut terminal_spawn_requests: MessageWriter<TerminalSpawnRequest>,
    mut chosen_writer: MessageWriter<vmux_ecs::ContributedCommandChosen>,
    mut inline_transition: MessageWriter<InlineTransitionRequested>,
    mut open_targets: MessageWriter<OpenPageTarget>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let focus = &*workspace;
    let webview = trigger.event().page;
    let request = &trigger.event().payload;
    let mut custom_keyboard_restore = false;
    let inline_stack = launcher_hosts
        .contains(webview)
        .then(|| child_of.get(webview).ok().map(|parent| parent.0))
        .flatten();
    let locale = locale
        .as_deref()
        .map(|locale| locale.0.clone())
        .unwrap_or_else(Locale::preferred);
    let value = OpenPageTargetOps::expanded_file_url(&request.value);
    if let Some(expanded) = OpenPageTargetOps::resolve_explicit_path(&value)
        && expanded.exists()
    {
        let directory = if expanded.is_dir() {
            &expanded
        } else {
            expanded.parent().unwrap_or(&expanded)
        };
        if let Some(pane) = focus.pane {
            terminal_spawn_requests.write(TerminalSpawnRequest {
                cwd: Some(directory.to_path_buf()),
                target: TerminalSpawnTarget::NewStackInPane(pane),
                metadata: Some(PageMetadata {
                    url: vmux_terminal::TerminalPlugin::url().to_string(),
                    title: locale.translate_with(
                        "command-terminal-path",
                        &[(
                            "path",
                            TranslationValue::String(&directory.display().to_string()),
                        )],
                    ),
                    ..default()
                }),
            });
            custom_keyboard_restore = true;
        }
    } else {
        let search_engine = search_engine
            .map(|setting| setting.0.as_str())
            .unwrap_or("google");
        let search_engine = search_engines.resolve(search_engine);
        let url = OpenPageTargetOps::normalize_url(&value, search_engine.as_ref());
        let inline_transitioned = if matches!(request.open, None | Some(OpenTarget::InPlace))
            && VmuxRoute::parse(&url).is_some_and(|route| route.supports_inline_transition())
            && let Some(stack) = inline_stack
        {
            inline_transition.write(InlineTransitionRequested { stack, webview });
            if let Some(proxy) = proxy.as_deref() {
                let _ = (**proxy).send_event(WinitUserEvent::WakeUp);
            }
            true
        } else {
            false
        };
        if !inline_transitioned && claimed_urls.contains(&url) {
            if let Some(pane) = focus.pane {
                chosen_writer.write(vmux_ecs::ContributedCommandChosen {
                    id: url,
                    stack: None,
                    pane: Some(pane),
                });
                custom_keyboard_restore = true;
            }
        } else {
            open_targets.write(OpenPageTarget {
                caller: webview,
                target: request.open,
                url,
            });
        }
    }
    commands.trigger(CommandBarDismiss::new(webview, !custom_keyboard_restore));
}

fn invoke(
    trigger: On<vmux_ecs::UiEvent<InvokeRequest>>,
    contributed_pages: ContributedPages,
    contributed_commands: Query<&ContributedCommand>,
    workspace: Single<&CommandBarWorkspaceSnapshot>,
    users: Query<Entity, With<vmux_ecs::team::User>>,
    mut chosen: MessageWriter<vmux_ecs::ContributedCommandChosen>,
    mut open_targets: MessageWriter<OpenPageTarget>,
    mut invocations: MessageWriter<CommandInvocation>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let request = &trigger.event().payload;
    let caller = users.single().unwrap_or(Entity::PLACEHOLDER);
    let mut custom_keyboard_restore = false;
    if contributed_commands
        .iter()
        .any(|command| command.id == request.id)
    {
        if let Some(pane) = workspace.pane {
            chosen.write(vmux_ecs::ContributedCommandChosen {
                id: request.id.clone(),
                stack: None,
                pane: Some(pane),
            });
            custom_keyboard_restore = true;
        }
    } else if let Some(url) = contributed_pages.page_url(&request.id) {
        open_targets.write(OpenPageTarget {
            caller: webview,
            target: request.open,
            url,
        });
        custom_keyboard_restore = true;
    } else {
        invocations.write(CommandInvocation::new(caller, &request.id));
    }
    commands.trigger(CommandBarDismiss::new(webview, !custom_keyboard_restore));
}
