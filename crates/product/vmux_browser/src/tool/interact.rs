use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{Added, Commands, Component, Entity, IntoScheduleConfigs, Populated};
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_ecs::{ProcessAnchor, ToolCallSet};
use vmux_tool::{QueryCall, ToolInputPlugin};

pub(super) struct InteractToolPlugin;

impl Plugin for InteractToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ToolInputPlugin::<BrowserScrollTool>::default(),
            ToolInputPlugin::<BrowserClickTool>::default(),
            ToolInputPlugin::<BrowserFillTool>::default(),
            ToolInputPlugin::<BrowserPressKeyTool>::default(),
            ToolInputPlugin::<BrowserHoverTool>::default(),
            ToolInputPlugin::<BrowserSelectTool>::default(),
        ))
        .add_systems(
            Update,
            (scroll, click, fill, press_key, hover, select).in_set(ToolCallSet::Dispatch),
        );
    }
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserScroll {
    pub pane: Option<String>,
    pub to: Option<String>,
    pub delta: Option<i32>,
    pub reference: Option<u32>,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserClick {
    pub pane: Option<String>,
    pub reference: u32,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserFill {
    pub pane: Option<String>,
    pub reference: u32,
    pub value: String,
    pub submit: bool,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserPressKey {
    pub pane: Option<String>,
    pub key: String,
    pub reference: Option<u32>,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserHover {
    pub pane: Option<String>,
    pub reference: u32,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[vmux_api::agent(Eq)]
pub(crate) struct AgentBrowserSelect {
    pub pane: Option<String>,
    pub reference: u32,
    pub value: String,
    pub anchor: Option<vmux_ecs::ProcessId>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ScrollTarget {
    Top,
    Bottom,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserScrollTool {
    to: Option<ScrollTarget>,
    delta: Option<i32>,
    #[serde(rename = "ref")]
    reference: Option<u32>,
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserClickTool {
    #[serde(rename = "ref")]
    reference: u32,
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserFillTool {
    #[serde(rename = "ref")]
    reference: u32,
    value: String,
    #[serde(default)]
    submit: bool,
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserPressKeyTool {
    key: String,
    #[serde(rename = "ref")]
    reference: Option<u32>,
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserHoverTool {
    #[serde(rename = "ref")]
    reference: u32,
    target: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserSelectTool {
    #[serde(rename = "ref")]
    reference: u32,
    value: String,
    target: Option<String>,
}

fn scroll(
    mut commands: Commands,
    requests: Populated<
        (Entity, Option<&ProcessAnchor>, &BrowserScrollTool),
        Added<BrowserScrollTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        let query = if args.to.is_some() == args.delta.is_some() {
            Err("browser_scroll requires exactly one of `to` or `delta`".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentBrowserScroll {
                pane: args
                    .target
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string),
                to: args.to.map(|target| {
                    match target {
                        ScrollTarget::Top => "top",
                        ScrollTarget::Bottom => "bottom",
                    }
                    .to_string()
                }),
                delta: args.delta,
                reference: args.reference,
                anchor: anchor.map(|anchor| anchor.0),
            }))
        };
        commands.entity(entity).insert(QueryCall(query));
    }
}

fn click(
    mut commands: Commands,
    requests: Populated<
        (Entity, Option<&ProcessAnchor>, &BrowserClickTool),
        Added<BrowserClickTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        let query = AgentRequest::try_from(AgentPayload(&AgentBrowserClick {
            pane: args
                .target
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            reference: args.reference,
            anchor: anchor.map(|anchor| anchor.0),
        }));
        commands.entity(entity).insert(QueryCall(query));
    }
}

fn fill(
    mut commands: Commands,
    requests: Populated<(Entity, Option<&ProcessAnchor>, &BrowserFillTool), Added<BrowserFillTool>>,
) {
    for (entity, anchor, args) in &requests {
        let query = AgentRequest::try_from(AgentPayload(&AgentBrowserFill {
            pane: args
                .target
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            reference: args.reference,
            value: args.value.clone(),
            submit: args.submit,
            anchor: anchor.map(|anchor| anchor.0),
        }));
        commands.entity(entity).insert(QueryCall(query));
    }
}

fn press_key(
    mut commands: Commands,
    requests: Populated<
        (Entity, Option<&ProcessAnchor>, &BrowserPressKeyTool),
        Added<BrowserPressKeyTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        let key = args.key.trim();
        let query = if key.is_empty() {
            Err("browser_press_key.key is empty".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentBrowserPressKey {
                pane: args
                    .target
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string),
                key: key.to_string(),
                reference: args.reference,
                anchor: anchor.map(|anchor| anchor.0),
            }))
        };
        commands.entity(entity).insert(QueryCall(query));
    }
}

fn hover(
    mut commands: Commands,
    requests: Populated<
        (Entity, Option<&ProcessAnchor>, &BrowserHoverTool),
        Added<BrowserHoverTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        let query = AgentRequest::try_from(AgentPayload(&AgentBrowserHover {
            pane: args
                .target
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            reference: args.reference,
            anchor: anchor.map(|anchor| anchor.0),
        }));
        commands.entity(entity).insert(QueryCall(query));
    }
}

fn select(
    mut commands: Commands,
    requests: Populated<
        (Entity, Option<&ProcessAnchor>, &BrowserSelectTool),
        Added<BrowserSelectTool>,
    >,
) {
    for (entity, anchor, args) in &requests {
        let query = AgentRequest::try_from(AgentPayload(&AgentBrowserSelect {
            pane: args
                .target
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            reference: args.reference,
            value: args.value.clone(),
            anchor: anchor.map(|anchor| anchor.0),
        }));
        commands.entity(entity).insert(QueryCall(query));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::App;

    #[test]
    fn browser_click_fill_press_key_hover_select_accept_zero_based_reference() {
        let mut app = App::new();
        app.add_plugins(crate::BrowserToolPlugin);
        let click_entity = app
            .world_mut()
            .spawn(BrowserClickTool {
                target: None,
                reference: 0,
            })
            .id();
        let fill_entity = app
            .world_mut()
            .spawn(BrowserFillTool {
                target: None,
                reference: 0,
                value: "hello".to_string(),
                submit: false,
            })
            .id();
        let key_entity = app
            .world_mut()
            .spawn(BrowserPressKeyTool {
                key: "Enter".to_string(),
                reference: Some(0),
                target: Some("pane:1".to_string()),
            })
            .id();
        let hover_entity = app
            .world_mut()
            .spawn(BrowserHoverTool {
                reference: 0,
                target: None,
            })
            .id();
        let select_entity = app
            .world_mut()
            .spawn(BrowserSelectTool {
                reference: 0,
                value: "Dark".to_string(),
                target: None,
            })
            .id();
        app.update();

        for entity in [
            click_entity,
            fill_entity,
            key_entity,
            hover_entity,
            select_entity,
        ] {
            let query = app.world().get::<QueryCall>(entity).unwrap();
            assert!(query.0.is_ok());
        }
    }
}
