use std::env;
use std::path::PathBuf;
use vmux_api::session::SessionRouteUrl;
use vmux_ecs::UiIpcEventPlugin;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::json;
use vmux_api::protocol::AgentCommandResult;
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
};
use vmux_ecs::{PageOpenId, PageOpenTarget};
use vmux_manifest::command::CommandBarWorkspaceSnapshot;
use vmux_session::{AgentId, Route};

use super::session::StartRequest;
use crate::event::SessionsCompare;

#[vmux_api::agent(Eq)]
pub(crate) struct AgentCompareSessions {
    pub(crate) prompt: String,
    pub(crate) agents: Vec<String>,
    pub(crate) cwd: Option<String>,
}

pub(crate) struct CompareSessionsPlugin;

impl Plugin for CompareSessionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiIpcEventPlugin::<(SessionsCompare,)>::default(),
            AgentRequestRoutePlugin::<AgentCompareSessions>::default(),
        ))
        .add_observer(on_ui)
        .add_systems(Update, on_agent.after(AgentRequestRouteSet));
    }
}

pub(crate) struct ComparePlan {
    pub(crate) prompt: String,
    pub(crate) agents: Vec<String>,
    pub(crate) cwd: PathBuf,
}

impl TryFrom<(&str, &[String], Option<&str>)> for ComparePlan {
    type Error = String;

    fn try_from((prompt, agents, cwd): (&str, &[String], Option<&str>)) -> Result<Self, String> {
        const MIN_AGENTS: usize = 2;
        const MAX_AGENTS: usize = 4;
        let prompt = prompt.trim();
        if prompt.is_empty() {
            return Err("compare_sessions.prompt is empty".to_string());
        }
        let mut unique = Vec::new();
        for raw in agents {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !unique.iter().any(|existing: &String| existing == trimmed) {
                unique.push(trimmed.to_string());
            }
        }
        if !(MIN_AGENTS..=MAX_AGENTS).contains(&unique.len()) {
            return Err(format!(
                "compare_sessions requires {} to {} distinct ACP providers",
                MIN_AGENTS, MAX_AGENTS
            ));
        }
        let cwd = match cwd.map(str::trim).filter(|value| !value.is_empty()) {
            Some(raw) => {
                let path = PathBuf::from(raw);
                if !path.is_absolute() {
                    return Err("compare_sessions.cwd must be an absolute path".to_string());
                }
                path
            }
            None => vmux_path::UserHome::try_from(())
                .ok()
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .or_else(|| env::current_dir().ok().filter(|path| path.is_absolute()))
                .unwrap_or_else(|| PathBuf::from("/")),
        };
        Ok(Self {
            prompt: prompt.to_string(),
            agents: unique,
            cwd,
        })
    }
}

fn on_ui(
    trigger: On<vmux_ecs::UiEvent<SessionsCompare>>,
    workspace: Option<Single<&CommandBarWorkspaceSnapshot>>,
    mut starts: MessageWriter<StartRequest>,
) {
    let payload = &trigger.event().payload;
    let fallback_cwd = workspace
        .as_deref()
        .and_then(|snapshot| snapshot.project_root.as_deref());
    let cwd = (!payload.cwd.trim().is_empty())
        .then_some(payload.cwd.as_str())
        .or(fallback_cwd);
    let Ok(plan) = ComparePlan::try_from((payload.prompt.as_str(), payload.agents.as_slice(), cwd))
    else {
        return;
    };
    let group = PageOpenId::new();
    let count = plan.agents.len();
    for (index, agent) in plan.agents.into_iter().enumerate() {
        starts.write(StartRequest::from((
            plan.prompt.clone(),
            plan.cwd.clone(),
            AgentId(agent),
            PageOpenTarget::SplitColumn {
                group,
                index,
                count,
            },
            Vec::new(),
        )));
    }
}

fn on_agent(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentCompareSessions>>,
    workspace: Option<Single<&CommandBarWorkspaceSnapshot>>,
    mut starts: MessageWriter<StartRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let fallback_cwd = workspace
        .as_deref()
        .and_then(|snapshot| snapshot.project_root.as_deref());
    for request in requests.read() {
        let cwd = request
            .payload
            .cwd
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .or(fallback_cwd);
        let result = match ComparePlan::try_from((
            request.payload.prompt.as_str(),
            request.payload.agents.as_slice(),
            cwd,
        )) {
            Ok(plan) => {
                let group = PageOpenId::new();
                let count = plan.agents.len();
                let mut launched = Vec::with_capacity(count);
                for (index, agent) in plan.agents.into_iter().enumerate() {
                    let start = StartRequest::from((
                        plan.prompt.clone(),
                        plan.cwd.clone(),
                        AgentId(agent.clone()),
                        PageOpenTarget::SplitColumn {
                            group,
                            index,
                            count,
                        },
                        Vec::new(),
                    ));
                    let id = start.create.id.clone();
                    let url = String::from(SessionRouteUrl(&Route::Session(id.clone()), "vmux"));
                    starts.write(start);
                    launched.push(json!({
                        "sid": id.0,
                        "agent": agent,
                        "url": url,
                    }));
                }
                AgentCommandResult::Text(json!({ "sessions": launched }).to_string())
            }
            Err(error) => AgentCommandResult::Error(error),
        };
        responses.write(AgentCommandResponse::from((request.reply, result)));
    }
}

#[cfg(test)]
mod tests {
    use vmux_contract::agent::AgentRequestDispatchPlugin;

    use super::*;

    #[test]
    fn compare_plan_enforces_bounds_and_deduplicates_providers() {
        assert!(ComparePlan::try_from(("", &["claude".into(), "codex".into()][..], None)).is_err());
        assert!(ComparePlan::try_from(("review", &["claude".into()][..], None)).is_err());
        assert!(
            ComparePlan::try_from((
                "review",
                &[
                    "claude".into(),
                    "codex".into(),
                    "gemini".into(),
                    "mistral-vibe".into(),
                    "extra".into(),
                ][..],
                None
            ))
            .is_err()
        );
        let plan = ComparePlan::try_from((
            "Compare architecture options",
            &[
                "claude".into(),
                "codex".into(),
                "claude".into(),
                "gemini".into(),
            ][..],
            Some("/repo"),
        ))
        .unwrap();
        assert_eq!(plan.prompt, "Compare architecture options");
        assert_eq!(plan.agents, vec!["claude", "codex", "gemini"]);
        assert_eq!(plan.cwd, PathBuf::from("/repo"));
        assert!(
            ComparePlan::try_from((
                "review",
                &["claude".into(), "codex".into()][..],
                Some("crates/foo")
            ))
            .is_err()
        );
    }

    #[test]
    fn compare_ui_event_broadcasts_start_requests_to_each_provider() {
        let mut app = App::new();
        app.add_message::<StartRequest>()
            .add_message::<AgentCommandResponse>()
            .add_plugins((
                vmux_ecs::UiIpcPlugin,
                AgentRequestDispatchPlugin,
                CompareSessionsPlugin,
            ));
        let page = app.world_mut().spawn_empty().id();
        app.world_mut().trigger(vmux_ecs::UiEvent {
            page,
            payload: SessionsCompare {
                prompt: "Audit this diff".to_string(),
                agents: vec!["claude".into(), "codex".into(), "mistral-vibe".into()],
                cwd: "/workspace".to_string(),
            },
        });
        app.update();
        let starts: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<StartRequest>>()
            .drain()
            .collect();
        assert_eq!(starts.len(), 3);
        let mut group = None;
        for (expected_idx, req) in starts.iter().enumerate() {
            match req.target {
                PageOpenTarget::SplitColumn {
                    group: g,
                    index,
                    count,
                } => {
                    assert_eq!(index, expected_idx);
                    assert_eq!(count, 3);
                    if let Some(prev) = group {
                        assert_eq!(g, prev);
                    } else {
                        group = Some(g);
                    }
                }
                ref other => panic!("expected SplitColumn target, got {other:?}"),
            }
        }
    }
}
