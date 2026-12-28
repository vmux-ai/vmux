use crate::SearchEngineSetting;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_winit::{EventLoopProxyWrapper, WinitUserEvent};
use vmux_api::VmuxRoute;
use vmux_api::command_bar::{
    InvokeRequest, OpenRequest as CommandBarPageOpenRequest, SearchEngine,
};
use vmux_api::open_target::{OpenTarget, PaneDirection};
use vmux_contract::launcher::{HostsLauncher, InlineTransitionRequested};
use vmux_contract::terminal::{TerminalSpawnRequest, TerminalSpawnTarget};
use vmux_ecs::{DomainSet, PageMetadata, PipelinePlugin};
use vmux_feature::command::{
    ClaimedUrl, CommandBarDismiss, CommandBarWorkspaceSnapshot, CommandInvocation,
    ContributedCommand, ContributedPage, ResolvedLocale,
};
use vmux_feature::manifest::FeatureManifest;
use vmux_ui::i18n::{Locale, TranslationValue};

pub(super) struct CommandBarInputPlugin;

impl Plugin for CommandBarInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            vmux_ecs::UiIpcEventPlugin::<(CommandBarPageOpenRequest, InvokeRequest)>::default(),
        ))
        .add_message::<OpenPageTarget>()
        .add_observer(open)
        .add_observer(invoke)
        .add_observer(open_terminal_path)
        .add_observer(wake_inline_transition)
        .add_observer(dispatch_invocation)
        .add_systems(Update, dispatch_open_target.in_set(DomainSet::Command));
    }
}

#[derive(Message, Clone)]
struct OpenPageTarget {
    caller: Entity,
    target: Option<OpenTarget>,
    url: String,
}

#[derive(Event)]
struct OpenTerminalPath {
    pane: Entity,
    directory: std::path::PathBuf,
}

#[derive(Event)]
struct InlineTransitionWake {
    stack: Entity,
    webview: Entity,
}

#[derive(Event)]
struct InvokeCommand {
    id: String,
}

fn open_terminal_path(
    trigger: On<OpenTerminalPath>,
    locales: Query<&ResolvedLocale>,
    mut terminal_spawn_requests: MessageWriter<TerminalSpawnRequest>,
) {
    let request = trigger.event();
    let locale = locales
        .iter()
        .next()
        .map(|locale| locale.0.clone())
        .unwrap_or_else(Locale::preferred);
    terminal_spawn_requests.write(TerminalSpawnRequest {
        cwd: Some(request.directory.clone()),
        target: TerminalSpawnTarget::NewStackInPane(request.pane),
        metadata: Some(PageMetadata {
            title: locale.translate_with(
                "command-terminal-path",
                &[(
                    "path",
                    TranslationValue::String(&request.directory.display().to_string()),
                )],
            ),
            ..Default::default()
        }),
    });
}

fn wake_inline_transition(
    trigger: On<InlineTransitionWake>,
    mut inline_transition: MessageWriter<InlineTransitionRequested>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
) {
    let request = trigger.event();
    inline_transition.write(InlineTransitionRequested {
        stack: request.stack,
        webview: request.webview,
    });
    if let Some(proxy) = proxy.as_deref() {
        let _ = (**proxy).send_event(WinitUserEvent::WakeUp);
    }
}

fn dispatch_invocation(
    trigger: On<InvokeCommand>,
    users: Query<Entity, With<vmux_contract::team::User>>,
    mut invocations: MessageWriter<CommandInvocation>,
) {
    let caller = users.single().unwrap_or(Entity::PLACEHOLDER);
    invocations.write(CommandInvocation::new(caller, &trigger.event().id));
}

fn dispatch_open_target(
    mut requests: PopulatedMessageReader<OpenPageTarget>,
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

#[derive(SystemParam)]
struct OpenBarSources<'w, 's> {
    setting: Option<Single<'w, 's, &'static SearchEngineSetting>>,
    manifests: Query<'w, 's, &'static FeatureManifest>,
    launcher_stacks: Query<'w, 's, &'static ChildOf, With<HostsLauncher>>,
    claimed_urls: Query<'w, 's, &'static ClaimedUrl>,
    workspace: Single<'w, 's, &'static CommandBarWorkspaceSnapshot>,
}

impl OpenBarSources<'_, '_> {
    fn resolve_active(&self) -> Option<SearchEngine> {
        let id = self
            .setting
            .as_deref()
            .map(|setting| setting.0.as_str())
            .unwrap_or("google");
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

    fn resolve_explicit_path(&self, value: &str) -> Option<std::path::PathBuf> {
        let trimmed = value.trim();
        let home = vmux_path::UserHome::current().map(std::path::PathBuf::from);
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

    fn expanded_file_url(&self, value: &str) -> String {
        let Some(path) = value.strip_prefix("file://") else {
            return value.to_string();
        };
        if path != "~" && !path.starts_with("~/") {
            return value.to_string();
        }
        match self.resolve_explicit_path(path) {
            Some(expanded) => format!("file://{}", expanded.display()),
            None => value.to_string(),
        }
    }

    fn normalize_url(&self, value: &str, search_engine: Option<&SearchEngine>) -> String {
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

fn open(
    trigger: On<vmux_ecs::UiEvent<CommandBarPageOpenRequest>>,
    sources: OpenBarSources,
    mut chosen_writer: MessageWriter<vmux_contract::ContributedCommandChosen>,
    mut open_targets: MessageWriter<OpenPageTarget>,
    mut commands: Commands,
) {
    let focus = &*sources.workspace;
    let webview = trigger.event().page;
    let request = &trigger.event().payload;
    let mut custom_keyboard_restore = false;
    let inline_stack = sources
        .launcher_stacks
        .get(webview)
        .ok()
        .map(|parent| parent.0);
    let value = sources.expanded_file_url(&request.value);
    if let Some(expanded) = sources.resolve_explicit_path(&value)
        && expanded.exists()
    {
        let directory = if expanded.is_dir() {
            &expanded
        } else {
            expanded.parent().unwrap_or(&expanded)
        };
        if let Some(pane) = focus.pane {
            commands.trigger(OpenTerminalPath {
                pane,
                directory: directory.to_path_buf(),
            });
            custom_keyboard_restore = true;
        }
    } else {
        let search_engine = sources.resolve_active();
        let url = sources.normalize_url(&value, search_engine.as_ref());
        let inline_transitioned = if matches!(request.open, None | Some(OpenTarget::InPlace))
            && VmuxRoute::parse(&url).is_some_and(|route| route.supports_inline_transition())
            && let Some(stack) = inline_stack
        {
            commands.trigger(InlineTransitionWake { stack, webview });
            true
        } else {
            false
        };
        let claimed = {
            let candidate = VmuxRoute::canonical(&url);
            sources.claimed_urls.iter().any(|claimed| {
                match (VmuxRoute::canonical(&claimed.0), candidate.as_ref()) {
                    (Some(claimed), Some(candidate)) => &claimed == candidate,
                    _ => claimed.0 == url,
                }
            })
        };
        if !inline_transitioned && claimed {
            if let Some(pane) = focus.pane {
                chosen_writer.write(vmux_contract::ContributedCommandChosen {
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
    contributed_pages: Query<&ContributedPage>,
    contributed_commands: Query<&ContributedCommand>,
    workspace: Single<&CommandBarWorkspaceSnapshot>,
    mut chosen: MessageWriter<vmux_contract::ContributedCommandChosen>,
    mut open_targets: MessageWriter<OpenPageTarget>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let request = &trigger.event().payload;
    let mut custom_keyboard_restore = false;
    if contributed_commands
        .iter()
        .any(|command| command.id == request.id)
    {
        if let Some(pane) = workspace.pane {
            chosen.write(vmux_contract::ContributedCommandChosen {
                id: request.id.clone(),
                stack: None,
                pane: Some(pane),
            });
            custom_keyboard_restore = true;
        }
    } else if let Some(url) = contributed_pages
        .iter()
        .find(|entry| entry.id == request.id)
        .map(|entry| entry.page.url.clone())
    {
        open_targets.write(OpenPageTarget {
            caller: webview,
            target: request.open,
            url,
        });
        custom_keyboard_restore = true;
    } else {
        commands.trigger(InvokeCommand {
            id: request.id.clone(),
        });
    }
    commands.trigger(CommandBarDismiss::new(webview, !custom_keyboard_restore));
}
