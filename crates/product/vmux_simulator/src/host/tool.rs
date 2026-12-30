use std::env;
use std::path::{Component as PathComponent, Path};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_ecs::ToolCallSet;
use vmux_manifest::manifest::ManifestPlugin;

use super::{
    AgentSimulatorButtonPress, AgentSimulatorConsoleLogs, AgentSimulatorKeyPress,
    AgentSimulatorRecordVideo, AgentSimulatorScreenshot, AgentSimulatorSwipe, AgentSimulatorTap,
    AgentSimulatorTypeText, AgentSimulatorUiConfig, AgentSimulatorVisualDiff, SimulatorButton,
};
use vmux_tool::{AddedTool, QueryCall, ToolInputPlugin};

pub struct SimulatorToolPlugin;

impl Plugin for SimulatorToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            ToolInputPlugin::<SimulatorScreenshot>::default(),
            ToolInputPlugin::<SimulatorTap>::default(),
            ToolInputPlugin::<SimulatorSwipe>::default(),
            ToolInputPlugin::<SimulatorType>::default(),
            ToolInputPlugin::<SimulatorKey>::default(),
            ToolInputPlugin::<SimulatorButtonInput>::default(),
            ToolInputPlugin::<SimulatorRecordVideo>::default(),
            ToolInputPlugin::<SimulatorVisualDiff>::default(),
            ToolInputPlugin::<SimulatorConsoleLogs>::default(),
            ToolInputPlugin::<SimulatorUiConfig>::default(),
        ))
        .add_systems(
            Update,
            (
                screenshot.pipe(apply_queries),
                tap.pipe(apply_queries),
                swipe.pipe(apply_queries),
                type_text.pipe(apply_queries),
                key.pipe(apply_queries),
                button.pipe(apply_queries),
                record_video.pipe(apply_queries),
                visual_diff.pipe(apply_queries),
                console_logs.pipe(apply_queries),
                ui_config.pipe(apply_queries),
            )
                .in_set(ToolCallSet::Dispatch),
        );
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatorScreenshot {}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatorTap {
    x: u32,
    y: u32,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatorSwipe {
    start_x: u32,
    start_y: u32,
    end_x: u32,
    end_y: u32,
    duration_ms: Option<u32>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatorType {
    text: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatorKey {
    keycode: u8,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ButtonArg {
    Home,
    Lock,
    Siri,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatorButtonInput {
    button: ButtonArg,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RecordActionArg {
    Start,
    Stop,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatorRecordVideo {
    action: RecordActionArg,
    output: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatorVisualDiff {
    baseline: String,
    current: Option<String>,
    diff_output: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatorConsoleLogs {
    seconds: Option<u32>,
    filter: Option<String>,
    limit: Option<u32>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum AppearanceArg {
    Light,
    Dark,
}

impl From<AppearanceArg> for &'static str {
    fn from(arg: AppearanceArg) -> Self {
        match arg {
            AppearanceArg::Light => "light",
            AppearanceArg::Dark => "dark",
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum ContentSizeArg {
    ExtraSmall,
    Small,
    Medium,
    Large,
    ExtraLarge,
    ExtraExtraLarge,
    ExtraExtraExtraLarge,
    AccessibilityMedium,
    AccessibilityLarge,
    AccessibilityExtraLarge,
    AccessibilityExtraExtraLarge,
    AccessibilityExtraExtraExtraLarge,
}

impl From<ContentSizeArg> for &'static str {
    fn from(arg: ContentSizeArg) -> Self {
        match arg {
            ContentSizeArg::ExtraSmall => "extra-small",
            ContentSizeArg::Small => "small",
            ContentSizeArg::Medium => "medium",
            ContentSizeArg::Large => "large",
            ContentSizeArg::ExtraLarge => "extra-large",
            ContentSizeArg::ExtraExtraLarge => "extra-extra-large",
            ContentSizeArg::ExtraExtraExtraLarge => "extra-extra-extra-large",
            ContentSizeArg::AccessibilityMedium => "accessibility-medium",
            ContentSizeArg::AccessibilityLarge => "accessibility-large",
            ContentSizeArg::AccessibilityExtraLarge => "accessibility-extra-large",
            ContentSizeArg::AccessibilityExtraExtraLarge => "accessibility-extra-extra-large",
            ContentSizeArg::AccessibilityExtraExtraExtraLarge => {
                "accessibility-extra-extra-extra-large"
            }
        }
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatorUiConfig {
    appearance: Option<AppearanceArg>,
    content_size: Option<ContentSizeArg>,
}

fn screenshot(
    calls: Populated<Entity, AddedTool<SimulatorScreenshot>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for entity in &calls {
        outcomes.push((
            entity,
            AgentRequest::try_from(AgentPayload(&AgentSimulatorScreenshot)),
        ));
    }
    outcomes
}

fn tap(
    requests: Populated<(Entity, &SimulatorTap), AddedTool<SimulatorTap>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        outcomes.push((
            entity,
            AgentRequest::try_from(AgentPayload(&AgentSimulatorTap {
                x: args.x,
                y: args.y,
            })),
        ));
    }
    outcomes
}

fn swipe(
    requests: Populated<(Entity, &SimulatorSwipe), AddedTool<SimulatorSwipe>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let duration_ms = args.duration_ms.unwrap_or(300);
        let query = if (1..=10_000).contains(&duration_ms) {
            AgentRequest::try_from(AgentPayload(&AgentSimulatorSwipe {
                start_x: args.start_x,
                start_y: args.start_y,
                end_x: args.end_x,
                end_y: args.end_y,
                duration_ms,
            }))
        } else {
            Err("simulator_swipe.duration_ms must be between 1 and 10000".to_string())
        };
        outcomes.push((entity, query));
    }
    outcomes
}

fn type_text(
    requests: Populated<(Entity, &SimulatorType), AddedTool<SimulatorType>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let query = if args.text.is_empty() {
            Err("simulator_type.text is empty".to_string())
        } else if args.text.contains('\0') {
            Err("simulator_type.text must not contain NUL bytes".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentSimulatorTypeText {
                text: args.text.clone(),
            }))
        };
        outcomes.push((entity, query));
    }
    outcomes
}

fn key(
    requests: Populated<(Entity, &SimulatorKey), AddedTool<SimulatorKey>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        outcomes.push((
            entity,
            AgentRequest::try_from(AgentPayload(&AgentSimulatorKeyPress {
                keycode: args.keycode,
            })),
        ));
    }
    outcomes
}

fn button(
    requests: Populated<(Entity, &SimulatorButtonInput), AddedTool<SimulatorButtonInput>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let button = match args.button {
            ButtonArg::Home => SimulatorButton::Home,
            ButtonArg::Lock => SimulatorButton::Lock,
            ButtonArg::Siri => SimulatorButton::Siri,
        };
        outcomes.push((
            entity,
            AgentRequest::try_from(AgentPayload(&AgentSimulatorButtonPress { button })),
        ));
    }
    outcomes
}

pub(super) struct SimulatorPathCheck<'a> {
    pub(super) raw: &'a str,
    pub(super) field: &'a str,
    pub(super) roots: Option<(&'a Path, Option<&'a Path>)>,
}

impl TryFrom<SimulatorPathCheck<'_>> for String {
    type Error = String;

    fn try_from(check: SimulatorPathCheck<'_>) -> Result<Self, Self::Error> {
        let owned_temp;
        let owned_cwd;
        let (temp_root, cwd) = match check.roots {
            Some(roots) => roots,
            None => {
                owned_temp = env::temp_dir();
                owned_cwd = env::current_dir().ok();
                (owned_temp.as_path(), owned_cwd.as_deref())
            }
        };
        let field = check.field;
        let trimmed = check.raw.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('-')
            || trimmed.contains('\0')
            || trimmed.chars().any(char::is_control)
            || Path::new(trimmed)
                .components()
                .any(|component| matches!(component, PathComponent::ParentDir))
        {
            return Err(format!("invalid {field} path"));
        }
        let usable_cwd = cwd.filter(|path| path.parent().is_some());
        let requested = Path::new(trimmed);
        if !requested.is_absolute() {
            if let Some(cwd) = usable_cwd
                && let Ok(scoped) = vmux_path::ScopedPath::resolve(cwd, requested)
            {
                return Ok(scoped.as_path().to_string_lossy().into_owned());
            }
            return Err(format!(
                "invalid {field} path: must be inside the workspace directory"
            ));
        }
        if temp_root.parent().is_some()
            && let Ok(scoped) = vmux_path::ScopedPath::resolve(temp_root, requested)
        {
            return Ok(scoped.as_path().to_string_lossy().into_owned());
        }
        if let Some(cwd) = usable_cwd
            && let Ok(scoped) = vmux_path::ScopedPath::resolve(cwd, requested)
        {
            return Ok(scoped.as_path().to_string_lossy().into_owned());
        }
        Err(format!(
            "invalid {field} path: must be inside the workspace or temp directory"
        ))
    }
}

fn record_video(
    requests: Populated<(Entity, &SimulatorRecordVideo), AddedTool<SimulatorRecordVideo>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let start = matches!(args.action, RecordActionArg::Start);
        let query = args
            .output
            .as_deref()
            .map(|raw| {
                String::try_from(SimulatorPathCheck {
                    raw,
                    field: "simulator_record_video.output",
                    roots: None,
                })
            })
            .transpose()
            .and_then(|output| {
                AgentRequest::try_from(AgentPayload(&AgentSimulatorRecordVideo { start, output }))
            });
        outcomes.push((entity, query));
    }
    outcomes
}

fn visual_diff(
    requests: Populated<(Entity, &SimulatorVisualDiff), AddedTool<SimulatorVisualDiff>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let query = (|| {
            let baseline = String::try_from(SimulatorPathCheck {
                raw: &args.baseline,
                field: "simulator_visual_diff.baseline",
                roots: None,
            })?;
            let current = args
                .current
                .as_deref()
                .map(|raw| {
                    String::try_from(SimulatorPathCheck {
                        raw,
                        field: "simulator_visual_diff.current",
                        roots: None,
                    })
                })
                .transpose()?;
            let diff_output = args
                .diff_output
                .as_deref()
                .map(|raw| {
                    String::try_from(SimulatorPathCheck {
                        raw,
                        field: "simulator_visual_diff.diff_output",
                        roots: None,
                    })
                })
                .transpose()?;
            AgentRequest::try_from(AgentPayload(&AgentSimulatorVisualDiff {
                baseline,
                current,
                diff_output,
            }))
        })();
        outcomes.push((entity, query));
    }
    outcomes
}

fn console_logs(
    requests: Populated<(Entity, &SimulatorConsoleLogs), AddedTool<SimulatorConsoleLogs>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        outcomes.push((
            entity,
            AgentRequest::try_from(AgentPayload(&AgentSimulatorConsoleLogs {
                seconds: args.seconds.unwrap_or(20).clamp(1, 300),
                filter: args.filter.clone(),
                limit: args.limit.unwrap_or(100).clamp(1, 500),
            })),
        ));
    }
    outcomes
}

fn ui_config(
    requests: Populated<(Entity, &SimulatorUiConfig), AddedTool<SimulatorUiConfig>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let query = if args.appearance.is_none() && args.content_size.is_none() {
            Err("simulator_ui_config requires appearance or content_size".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentSimulatorUiConfig {
                appearance: args.appearance.map(|value| <&str>::from(value).to_string()),
                content_size: args
                    .content_size
                    .map(|value| <&str>::from(value).to_string()),
            }))
        };
        outcomes.push((entity, query));
    }
    outcomes
}

fn apply_queries(
    In(outcomes): In<Vec<(Entity, Result<AgentRequest, String>)>>,
    mut commands: Commands,
) {
    for (entity, query) in outcomes {
        commands.entity(entity).insert(QueryCall(query));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::JsonArguments;
    use vmux_tool::{Catalog, CatalogQuery, Invocation, ToolDispatchError, ToolRegistryPlugin};

    struct SimulatorToolFixture;

    impl SimulatorToolFixture {
        fn app() -> App {
            let mut app = App::new();
            app.add_plugins((ToolRegistryPlugin, SimulatorToolPlugin));
            app.update();
            app
        }

        fn definitions() -> Vec<String> {
            let mut app = Self::app();
            let request = app.world_mut().spawn(CatalogQuery).id();
            app.update();
            app.world_mut()
                .entity_mut(request)
                .take::<Catalog>()
                .unwrap()
                .0
                .into_iter()
                .map(|definition| definition.name)
                .collect()
        }

        fn dispatch(name: &str, arguments: serde_json::Value) -> Result<AgentRequest, String> {
            let mut app = Self::app();
            let request = app
                .world_mut()
                .spawn((
                    Name::new(name.to_string()),
                    JsonArguments(arguments),
                    Invocation,
                ))
                .id();
            app.update();
            if let Some(query) = app.world_mut().entity_mut(request).take::<QueryCall>() {
                return query.0;
            }
            let error = app
                .world_mut()
                .entity_mut(request)
                .take::<ToolDispatchError>()
                .unwrap();
            Err(error.0)
        }
    }

    #[test]
    fn manifest_registers_simulator_tools() {
        assert_eq!(
            SimulatorToolFixture::definitions(),
            [
                "simulator_screenshot",
                "simulator_tap",
                "simulator_swipe",
                "simulator_type",
                "simulator_key",
                "simulator_button",
                "simulator_record_video",
                "simulator_visual_diff",
                "simulator_console_logs",
                "simulator_ui_config",
            ]
        );
    }

    #[test]
    fn simulator_controls_dispatch_typed_queries() {
        let screenshot =
            SimulatorToolFixture::dispatch("simulator_screenshot", serde_json::json!({})).unwrap();
        assert_eq!(
            AgentPayload::<Option<AgentSimulatorScreenshot>>::try_from(&screenshot)
                .unwrap()
                .0,
            Some(AgentSimulatorScreenshot)
        );
        let tap = SimulatorToolFixture::dispatch(
            "simulator_tap",
            serde_json::json!({"x": 120, "y": 240}),
        )
        .unwrap();
        assert_eq!(
            AgentPayload::<Option<AgentSimulatorTap>>::try_from(&tap)
                .unwrap()
                .0,
            Some(AgentSimulatorTap { x: 120, y: 240 })
        );
        let swipe = SimulatorToolFixture::dispatch(
            "simulator_swipe",
            serde_json::json!({
                "start_x": 100,
                "start_y": 700,
                "end_x": 100,
                "end_y": 200,
            }),
        )
        .unwrap();
        assert_eq!(
            AgentPayload::<Option<AgentSimulatorSwipe>>::try_from(&swipe)
                .unwrap()
                .0,
            Some(AgentSimulatorSwipe {
                start_x: 100,
                start_y: 700,
                end_x: 100,
                end_y: 200,
                duration_ms: 300,
            })
        );
        let text =
            SimulatorToolFixture::dispatch("simulator_type", serde_json::json!({"text": "hello"}))
                .unwrap();
        assert_eq!(
            AgentPayload::<Option<AgentSimulatorTypeText>>::try_from(&text)
                .unwrap()
                .0,
            Some(AgentSimulatorTypeText {
                text: "hello".to_string(),
            })
        );
        let key =
            SimulatorToolFixture::dispatch("simulator_key", serde_json::json!({"keycode": 40}))
                .unwrap();
        assert_eq!(
            AgentPayload::<Option<AgentSimulatorKeyPress>>::try_from(&key)
                .unwrap()
                .0,
            Some(AgentSimulatorKeyPress { keycode: 40 })
        );
        let button = SimulatorToolFixture::dispatch(
            "simulator_button",
            serde_json::json!({"button": "home"}),
        )
        .unwrap();
        assert_eq!(
            AgentPayload::<Option<AgentSimulatorButtonPress>>::try_from(&button)
                .unwrap()
                .0,
            Some(AgentSimulatorButtonPress {
                button: SimulatorButton::Home,
            })
        );
    }

    #[test]
    fn simulator_controls_reject_invalid_values() {
        assert!(
            SimulatorToolFixture::dispatch("simulator_type", serde_json::json!({"text": ""}))
                .is_err()
        );
        assert!(
            SimulatorToolFixture::dispatch(
                "simulator_swipe",
                serde_json::json!({
                    "start_x": 0,
                    "start_y": 0,
                    "end_x": 1,
                    "end_y": 1,
                    "duration_ms": 0,
                }),
            )
            .is_err()
        );
    }

    #[test]
    fn path_check_rejects_filesystem_root_cwd_bypass() {
        let base = vmux_test::TempDir::new("vmux-sim-path").unwrap();
        let temp_root = base.create_dir("temp").unwrap();
        let outside = base.create_dir("outside").unwrap();
        let outside_file = outside.join("secret.txt");
        let root = Path::new("/");

        assert!(
            String::try_from(SimulatorPathCheck {
                raw: outside_file.to_str().unwrap(),
                field: "output",
                roots: Some((&temp_root, Some(root))),
            })
            .is_err()
        );
        assert!(
            String::try_from(SimulatorPathCheck {
                raw: "relative.png",
                field: "output",
                roots: Some((&temp_root, Some(root))),
            })
            .is_err()
        );
        let inside_temp = temp_root.join("recording.mp4");
        assert!(
            String::try_from(SimulatorPathCheck {
                raw: inside_temp.to_str().unwrap(),
                field: "output",
                roots: Some((&temp_root, Some(root))),
            })
            .is_ok()
        );
    }
}
