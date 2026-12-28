use std::cmp::Reverse;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::CommandBarPage;
#[cfg(test)]
use vmux_contract::session::SessionId;
use vmux_contract::session::{AgentId, Session};
use vmux_ecs::{Cwd, DomainSet, EntityTarget, LastActivatedAt, PipelinePlugin};
use vmux_feature::command::{CommandBarWorkDirectory, ContributedPage};

use super::acp::environment::AcpEnvConfig;
use super::acp::installed::{InstalledAgent, InstalledSet};
use super::acp::registry::RegistryAgent;
use vmux_contract::session::Route as SessionRoute;

pub(super) struct CommandBarPlugin;

impl Plugin for CommandBarPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin).add_systems(
            Update,
            (sync_work_directories, retire, publish)
                .chain()
                .in_set(DomainSet::Command)
                .after(InstalledSet),
        );
    }
}

fn sync_work_directories(
    sessions: Query<Ref<Cwd>, With<Session>>,
    stacks: Populated<(
        Entity,
        Ref<EntityTarget<Session>>,
        Option<&CommandBarWorkDirectory>,
    )>,
    mut commands: Commands,
) {
    for (stack, target, current) in &stacks {
        let Ok(cwd) = sessions.get(vmux_ecs::EntityTargetOps(*target).entity()) else {
            if current.is_some() {
                commands.entity(stack).remove::<CommandBarWorkDirectory>();
            }
            continue;
        };
        if !target.is_added() && !cwd.is_changed() {
            continue;
        }
        let next = CommandBarWorkDirectory(cwd.0.to_string_lossy().into_owned());
        if current != Some(&next) {
            commands.entity(stack).insert(next);
        }
    }
}

fn retire(
    agents: Populated<
        Entity,
        (
            With<RegistryAgent>,
            With<ContributedPage>,
            Without<InstalledAgent>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &agents {
        commands.entity(entity).remove::<ContributedPage>();
    }
}

fn publish(
    agents: Query<(Entity, &RegistryAgent, Option<&ContributedPage>), With<InstalledAgent>>,
    sessions: Query<(&AgentId, Option<&LastActivatedAt>), With<Session>>,
    env: Option<Res<AcpEnvConfig>>,
    mut commands: Commands,
) {
    let mut recent = Vec::<(String, i64)>::new();
    for (agent_id, timestamp) in &sessions {
        let timestamp = timestamp.map_or(i64::MIN, |timestamp| timestamp.0);
        if let Some((_, current)) = recent
            .iter_mut()
            .find(|(candidate, _)| candidate == &agent_id.0)
        {
            *current = (*current).max(timestamp);
        } else {
            recent.push((agent_id.0.clone(), timestamp));
        }
    }
    recent.sort_by(|(left_agent, left_time), (right_agent, right_time)| {
        Reverse(*left_time)
            .cmp(&Reverse(*right_time))
            .then_with(|| left_agent.cmp(right_agent))
    });

    let mut pages = Vec::new();
    for (entity, agent, _) in &agents {
        pages.push((
            entity,
            ContributedPage {
                id: agent.id.clone(),
                rank: 0,
                page: CommandBarPage {
                    url: SessionRoute::manager_for_agent("vmux", &agent.id),
                    title: agent.name.clone(),
                    keywords: vec![agent.id.clone(), "acp".to_string(), "agent".to_string()],
                    icon: agent
                        .icon
                        .as_ref()
                        .map(|icon| vmux_api::PageIcon::Favicon(icon.clone()))
                        .unwrap_or_default(),
                    shortcut: String::new(),
                    prompt_target: true,
                    startup: false,
                    is_local: crate::host::local_models::LocalAgentAllowed::from((
                        agent.id.as_str(),
                        None,
                        env.as_deref(),
                    ))
                    .0,
                    ..Default::default()
                },
            },
        ));
    }
    pages.sort_by(|(_, left), (_, right)| {
        let left_rank = recent
            .iter()
            .position(|(agent_id, _)| agent_id == &left.id)
            .unwrap_or(usize::MAX);
        let right_rank = recent
            .iter()
            .position(|(agent_id, _)| agent_id == &right.id)
            .unwrap_or(usize::MAX);
        left_rank.cmp(&right_rank).then_with(|| {
            left.page
                .title
                .to_lowercase()
                .cmp(&right.page.title.to_lowercase())
        })
    });
    for (rank, (entity, mut page)) in pages.into_iter().enumerate() {
        page.rank = rank;
        let Ok((_, _, current)) = agents.get(entity) else {
            continue;
        };
        if current != Some(&page) {
            commands.entity(entity).insert(page);
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_ecs::ProcessId;
    use vmux_feature::command::ContributedPage;

    use super::*;
    #[test]
    fn installed_agents_contribute_pages_in_recent_order() {
        let mut app = App::new();
        app.add_systems(Update, publish);
        app.world_mut().spawn((
            RegistryAgent::test(
                "claude-acp",
                "Claude Agent",
                Some("https://cdn.example/claude-acp.svg"),
            ),
            InstalledAgent,
        ));
        app.world_mut()
            .spawn((RegistryAgent::test("codex", "Codex", None), InstalledAgent));
        app.world_mut().spawn((
            Session,
            SessionId("session".into()),
            AgentId("codex".into()),
            Cwd::default(),
            vmux_ecs::ProcessAnchor(ProcessId::default()),
            LastActivatedAt(20),
        ));

        app.update();

        let mut query = app.world_mut().query::<&ContributedPage>();
        let mut pages = query.iter(app.world()).cloned().collect::<Vec<_>>();
        pages.sort_by_key(|page| page.rank);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].id, "codex");
        assert_eq!(pages[1].id, "claude-acp");
        assert_eq!(pages[0].page.url, "vmux://sessions/inbox?agent=codex");
        assert_eq!(pages[1].page.url, "vmux://sessions/inbox?agent=claude-acp");
        assert!(matches!(
            pages[1].page.icon,
            vmux_api::PageIcon::Favicon(ref icon)
                if icon == "https://cdn.example/claude-acp.svg"
        ));
    }
}
