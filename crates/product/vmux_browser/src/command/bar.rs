use crate::SearchEngineSetting;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_winit::{EventLoopProxyWrapper, WinitUserEvent};
use std::path::PathBuf;
use url::form_urlencoded;
use vmux_api::command_bar::{InvokeRequest, OpenRequest as CommandBarPageOpenRequest};
use vmux_api::open_target::{OpenTarget, PaneDirection};
use vmux_api::{CanonicalRoute, VmuxRoute};
use vmux_contract::ContributedCommandChosen;
use vmux_contract::launcher::{HostsLauncher, InlineTransitionRequested};
use vmux_contract::team::User;
use vmux_contract::terminal::{TerminalSpawnRequest, TerminalSpawnTarget};
use vmux_ecs::{DomainSet, JsonArguments, PageMetadata, PipelinePlugin, UiEvent, UiIpcEventPlugin};
use vmux_manifest::command::{
    ClaimedUrl, CommandBarDismiss, CommandBarWorkspaceSnapshot, CommandInvocation,
    ContributedCommand, ContributedPage, ResolvedLocale,
};
use vmux_manifest::manifest::FeatureManifest;
use vmux_path::{LoopbackHost, NavigationAnalysis, NavigationText, UserHome};
use vmux_ui::i18n::{FormattedText, TranslationValue};

pub(super) struct CommandBarInputPlugin;

impl Plugin for CommandBarInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            UiIpcEventPlugin::<(CommandBarPageOpenRequest, InvokeRequest)>::default(),
        ))
        .add_message::<ContributedCommandChosen>()
        .add_message::<OpenPageTarget>()
        .add_observer(open)
        .add_observer(invoke)
        .add_observer(open_terminal_path)
        .add_observer(wake_inline_transition)
        .add_observer(emit_invocation)
        .add_systems(Update, route_open_target.in_set(DomainSet::Command));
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
    directory: PathBuf,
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
        .unwrap_or_default();
    terminal_spawn_requests.write(TerminalSpawnRequest {
        cwd: Some(request.directory.clone()),
        target: TerminalSpawnTarget::NewStackInPane(request.pane),
        metadata: Some(PageMetadata {
            title: String::from(FormattedText(
                &locale,
                "command-terminal-path",
                &[(
                    "path",
                    TranslationValue::String(&request.directory.display().to_string()),
                )],
            )),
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

fn emit_invocation(
    trigger: On<InvokeCommand>,
    users: Query<Entity, With<User>>,
    mut invocations: MessageWriter<CommandInvocation>,
) {
    let caller = users.single().unwrap_or(Entity::PLACEHOLDER);
    invocations.write(CommandInvocation::from((caller, &trigger.event().id)));
}

fn route_open_target(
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
        command_invocations.write(CommandInvocation {
            caller: request.caller,
            id: id.to_string(),
            arguments: JsonArguments(arguments),
        });
    }
}

fn open(
    trigger: On<UiEvent<CommandBarPageOpenRequest>>,
    setting: Option<Single<&SearchEngineSetting>>,
    manifests: Query<&FeatureManifest>,
    launcher_stacks: Query<&ChildOf, With<HostsLauncher>>,
    claimed_urls: Query<&ClaimedUrl>,
    workspace: Single<&CommandBarWorkspaceSnapshot>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let request = &trigger.event().payload;
    let mut custom_keyboard_restore = false;
    let home = UserHome::try_from(()).ok().map(PathBuf::from);
    let value = match (request.value.strip_prefix("file://"), home.as_ref()) {
        (Some("~"), Some(h)) => format!("file://{}", h.display()),
        (Some(path), Some(h)) if let Some(rest) = path.strip_prefix("~/") => {
            format!("file://{}", h.join(rest).display())
        }
        _ => request.value.clone(),
    };
    let trimmed = value.trim();
    let explicit_path = match trimmed {
        "~" => home,
        s if let Some(rest) = s.strip_prefix("~/") => home.map(|h| h.join(rest)),
        s if s.starts_with('/') || s.starts_with("./") || s.starts_with("../") => {
            Some(PathBuf::from(s))
        }
        _ => None,
    };
    if let Some(expanded) = explicit_path.filter(|p| p.exists()) {
        if let Some(pane) = workspace.pane {
            let directory = if expanded.is_dir() {
                expanded
            } else {
                expanded.parent().unwrap_or(&expanded).to_path_buf()
            };
            commands.trigger(OpenTerminalPath { pane, directory });
            custom_keyboard_restore = true;
        }
    } else {
        let id = setting.as_deref().map_or("google", |s| s.0.as_str());
        let engine = manifests
            .iter()
            .flat_map(|m| m.search_engines.iter())
            .find(|e| e.id == id);
        let query = NavigationAnalysis::from(NavigationText(trimmed));
        let url = if query.is_data_uri || (trimmed.contains("://") && query.looks_like_url) {
            trimmed.to_string()
        } else if query.looks_like_url {
            let host = trimmed.split('/').next().unwrap_or(trimmed);
            let scheme = if bool::from(LoopbackHost(host)) {
                "http"
            } else {
                "https"
            };
            format!("{scheme}://{trimmed}")
        } else if let Some(e) = engine {
            let query: String = form_urlencoded::byte_serialize(trimmed.as_bytes()).collect();
            e.query_url.replace("{query}", &query)
        } else {
            trimmed.to_string()
        };
        let inline_stack = launcher_stacks.get(webview).ok().map(|parent| parent.0);
        let inline_transitioned = matches!(request.open, None | Some(OpenTarget::InPlace))
            && VmuxRoute::try_from(url.as_str()).ok().is_some_and(|r| {
                r.as_ref().host_str() == Some("sessions") && Vec::<&str>::from(&r).get(1).is_none()
            })
            && inline_stack.is_some();
        if inline_transitioned && let Some(stack) = inline_stack {
            commands.trigger(InlineTransitionWake { stack, webview });
        }
        let candidate = VmuxRoute::try_from(url.as_str())
            .ok()
            .map(|r| VmuxRoute::from(CanonicalRoute(&r)).to_string());
        let claimed = claimed_urls.iter().any(|claimed| {
            let route = VmuxRoute::try_from(claimed.0.as_str())
                .ok()
                .map(|r| VmuxRoute::from(CanonicalRoute(&r)).to_string());
            match (route, candidate.as_ref()) {
                (Some(claimed), Some(candidate)) => &claimed == candidate,
                _ => claimed.0 == url,
            }
        });
        if !inline_transitioned && claimed {
            if let Some(pane) = workspace.pane {
                commands.write_message(ContributedCommandChosen {
                    id: url,
                    stack: None,
                    pane: Some(pane),
                });
                custom_keyboard_restore = true;
            }
        } else {
            commands.write_message(OpenPageTarget {
                caller: webview,
                target: request.open,
                url,
            });
        }
    }
    commands.trigger(CommandBarDismiss {
        webview,
        restore_keyboard: !custom_keyboard_restore,
    });
}

fn invoke(
    trigger: On<UiEvent<InvokeRequest>>,
    contributed_pages: Query<&ContributedPage>,
    contributed_commands: Query<&ContributedCommand>,
    workspace: Single<&CommandBarWorkspaceSnapshot>,
    mut chosen: MessageWriter<ContributedCommandChosen>,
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
            chosen.write(ContributedCommandChosen {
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
    commands.trigger(CommandBarDismiss {
        webview,
        restore_keyboard: !custom_keyboard_restore,
    });
}
