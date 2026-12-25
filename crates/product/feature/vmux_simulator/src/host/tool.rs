use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_ecs::ToolCallSet;
use vmux_feature::manifest::FeaturePlugin;

use super::{
    AgentSimulatorButtonPress, AgentSimulatorConsoleLogs, AgentSimulatorKeyPress,
    AgentSimulatorRecordVideo, AgentSimulatorScreenshot, AgentSimulatorSwipe, AgentSimulatorTap,
    AgentSimulatorTypeText, AgentSimulatorUiConfig, AgentSimulatorVisualDiff, SimulatorButton,
};
use vmux_tool::{AddedTool, ToolInputPlugin, ToolQuery};

pub struct SimulatorToolPlugin;

impl Plugin for SimulatorToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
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
                screenshot
                    .pipe(apply_queries)
                    .run_if(any_with_component::<SimulatorScreenshot>),
                tap.pipe(apply_queries)
                    .run_if(any_with_component::<SimulatorTap>),
                swipe
                    .pipe(apply_queries)
                    .run_if(any_with_component::<SimulatorSwipe>),
                type_text
                    .pipe(apply_queries)
                    .run_if(any_with_component::<SimulatorType>),
                key.pipe(apply_queries)
                    .run_if(any_with_component::<SimulatorKey>),
                button
                    .pipe(apply_queries)
                    .run_if(any_with_component::<SimulatorButtonInput>),
                record_video
                    .pipe(apply_queries)
                    .run_if(any_with_component::<SimulatorRecordVideo>),
                visual_diff
                    .pipe(apply_queries)
                    .run_if(any_with_component::<SimulatorVisualDiff>),
                console_logs
                    .pipe(apply_queries)
                    .run_if(any_with_component::<SimulatorConsoleLogs>),
                ui_config
                    .pipe(apply_queries)
                    .run_if(any_with_component::<SimulatorUiConfig>),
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

impl AppearanceArg {
    fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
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

impl ContentSizeArg {
    fn as_str(self) -> &'static str {
        match self {
            Self::ExtraSmall => "extra-small",
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
            Self::ExtraLarge => "extra-large",
            Self::ExtraExtraLarge => "extra-extra-large",
            Self::ExtraExtraExtraLarge => "extra-extra-extra-large",
            Self::AccessibilityMedium => "accessibility-medium",
            Self::AccessibilityLarge => "accessibility-large",
            Self::AccessibilityExtraLarge => "accessibility-extra-large",
            Self::AccessibilityExtraExtraLarge => "accessibility-extra-extra-large",
            Self::AccessibilityExtraExtraExtraLarge => "accessibility-extra-extra-extra-large",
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
    calls: Query<Entity, AddedTool<SimulatorScreenshot>>,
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
    requests: Query<(Entity, &SimulatorTap), AddedTool<SimulatorTap>>,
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
    requests: Query<(Entity, &SimulatorSwipe), AddedTool<SimulatorSwipe>>,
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
    requests: Query<(Entity, &SimulatorType), AddedTool<SimulatorType>>,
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
    requests: Query<(Entity, &SimulatorKey), AddedTool<SimulatorKey>>,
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
    requests: Query<(Entity, &SimulatorButtonInput), AddedTool<SimulatorButtonInput>>,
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

pub(super) struct SimulatorPathCheck<'a>(pub(super) &'a str);

impl SimulatorPathCheck<'_> {
    pub(super) fn validate(&self, field: &str) -> Result<String, String> {
        let temp_root = std::env::temp_dir();
        let cwd = std::env::current_dir().ok();
        self.validate_with_roots(field, &temp_root, cwd.as_deref())
    }

    fn validate_with_roots(
        &self,
        field: &str,
        temp_root: &std::path::Path,
        cwd: Option<&std::path::Path>,
    ) -> Result<String, String> {
        let trimmed = self.0.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('-')
            || trimmed.contains('\0')
            || trimmed.chars().any(char::is_control)
            || std::path::Path::new(trimmed)
                .components()
                .any(|component| matches!(component, std::path::Component::ParentDir))
        {
            return Err(format!("invalid {field} path"));
        }
        let usable_cwd = cwd.filter(|path| path.parent().is_some());
        let requested = std::path::Path::new(trimmed);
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

    pub(super) fn validate_optional(
        raw: Option<&str>,
        field: &str,
    ) -> Result<Option<std::path::PathBuf>, String> {
        raw.map(|value| {
            SimulatorPathCheck(value)
                .validate(field)
                .map(std::path::PathBuf::from)
        })
        .transpose()
    }
}

fn record_video(
    requests: Query<(Entity, &SimulatorRecordVideo), AddedTool<SimulatorRecordVideo>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let start = matches!(args.action, RecordActionArg::Start);
        let query = args
            .output
            .as_deref()
            .map(|path| SimulatorPathCheck(path).validate("simulator_record_video.output"))
            .transpose()
            .and_then(|output| {
                AgentRequest::try_from(AgentPayload(&AgentSimulatorRecordVideo { start, output }))
            });
        outcomes.push((entity, query));
    }
    outcomes
}

fn visual_diff(
    requests: Query<(Entity, &SimulatorVisualDiff), AddedTool<SimulatorVisualDiff>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let query = (|| {
            let baseline =
                SimulatorPathCheck(&args.baseline).validate("simulator_visual_diff.baseline")?;
            let current = args
                .current
                .as_deref()
                .map(|path| SimulatorPathCheck(path).validate("simulator_visual_diff.current"))
                .transpose()?;
            let diff_output = args
                .diff_output
                .as_deref()
                .map(|path| SimulatorPathCheck(path).validate("simulator_visual_diff.diff_output"))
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
    requests: Query<(Entity, &SimulatorConsoleLogs), AddedTool<SimulatorConsoleLogs>>,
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
    requests: Query<(Entity, &SimulatorUiConfig), AddedTool<SimulatorUiConfig>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let query = if args.appearance.is_none() && args.content_size.is_none() {
            Err("simulator_ui_config requires appearance or content_size".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentSimulatorUiConfig {
                appearance: args.appearance.map(|value| value.as_str().to_string()),
                content_size: args.content_size.map(|value| value.as_str().to_string()),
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
        commands.entity(entity).insert(ToolQuery(query));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::JsonArguments;
    use vmux_tool::{
        ToolCatalog, ToolCatalogRequest, ToolDispatchError, ToolInvocation, ToolRegistryPlugin,
    };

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
            let request = app.world_mut().spawn(ToolCatalogRequest).id();
            app.update();
            app.world_mut()
                .entity_mut(request)
                .take::<ToolCatalog>()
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
                    ToolInvocation,
                ))
                .id();
            app.update();
            if let Some(query) = app.world_mut().entity_mut(request).take::<ToolQuery>() {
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
        let base = vmux_test::TestTempDir::new("vmux-sim-path").unwrap();
        let temp_root = base.create_dir("temp").unwrap();
        let outside = base.create_dir("outside").unwrap();
        let outside_file = outside.join("secret.txt");
        let root = std::path::Path::new("/");

        assert!(
            SimulatorPathCheck(outside_file.to_str().unwrap())
                .validate_with_roots("output", &temp_root, Some(root))
                .is_err()
        );
        assert!(
            SimulatorPathCheck("relative.png")
                .validate_with_roots("output", &temp_root, Some(root))
                .is_err()
        );
        let inside_temp = temp_root.join("recording.mp4");
        assert!(
            SimulatorPathCheck(inside_temp.to_str().unwrap())
                .validate_with_roots("output", &temp_root, Some(root))
                .is_ok()
        );
    }
}
