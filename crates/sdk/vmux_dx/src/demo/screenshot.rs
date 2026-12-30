use std::error::Error;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use vmux_ecs::cli::{CliArgValue, CliFlag, CliInvocation};

use crate::Result;
use crate::platform::demo::{CapturedScreenshot, StudioScreenshotSupported};

pub use self::preset::{
    AgentChoice, BackdropKind, BackdropTheme, CaptureFrame, CaptureTrigger, ConversationStage,
    DEFAULT_APP, DEFAULT_CONVERSATION_TIMEOUT_MS, DEFAULT_PADDING, DEFAULT_PRESETS_PATH,
    DEFAULT_PROFILE, DEFAULT_SETTLE_MS, DEFAULT_STAGED_SETTLE_MS, ImageFormat, MAX_PADDING,
    MAX_SETTLE_MS, ScreenshotCatalog, ScreenshotPreset, StageArrangement, StagePage,
};
use self::session::{ConversationStageWire, LayoutStageRetry, ScreenshotSession};
pub use self::stage::{STAGED_TAB_NAME, StagedLayout};

mod preset;
mod session;
mod stage;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenshotRequest {
    pub name: String,
    pub output: PathBuf,
    pub format: ImageFormat,
    pub backdrop: BackdropKind,
    pub theme: BackdropTheme,
    pub wallpaper: Option<PathBuf>,
    pub padding: u32,
    pub app: String,
    pub pid: Option<u32>,
    pub profile: Option<String>,
    pub agent: Option<String>,
    pub seed: Option<u64>,
    pub settle_ms: u64,
    pub stage_pages: Vec<StagePage>,
    pub conversation: Option<ConversationStage>,
    pub arrangement: StageArrangement,
}

impl From<(&Self, &Path)> for ScreenshotRequest {
    fn from((request, root): (&Self, &Path)) -> Self {
        let resolve = |path: &PathBuf| {
            if path.is_absolute() {
                path.clone()
            } else {
                root.join(path)
            }
        };
        let conversation = request
            .conversation
            .as_ref()
            .map(|stage| ConversationStage {
                cwd: stage.cwd.as_ref().map(resolve),
                ..stage.clone()
            });
        Self {
            output: resolve(&request.output),
            wallpaper: request.wallpaper.as_ref().map(resolve),
            conversation,
            ..request.clone()
        }
    }
}

impl From<&ScreenshotRequest> for StagedLayout {
    fn from(request: &ScreenshotRequest) -> Self {
        Self {
            arrangement: request.arrangement,
            pages: request.stage_pages.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenshotOptions {
    pub out: Option<PathBuf>,
    pub preset: Option<String>,
    pub presets_file: Option<PathBuf>,
    pub backdrop: BackdropKind,
    pub theme: Option<BackdropTheme>,
    pub wallpaper: Option<PathBuf>,
    pub padding: u32,
    pub app: String,
    pub pid: Option<u32>,
    pub profile: Option<String>,
    pub agent: Option<String>,
    pub seed: Option<u64>,
    pub settle_ms: Option<u64>,
    pub stage_pages: Option<Vec<StagePage>>,
    pub no_stage: bool,
}

impl Default for ScreenshotOptions {
    fn default() -> Self {
        Self {
            out: None,
            preset: None,
            presets_file: None,
            backdrop: BackdropKind::Os,
            theme: None,
            wallpaper: None,
            padding: DEFAULT_PADDING,
            app: DEFAULT_APP.to_owned(),
            pid: None,
            profile: None,
            agent: None,
            seed: None,
            settle_ms: None,
            stage_pages: None,
            no_stage: false,
        }
    }
}

impl TryFrom<&CliInvocation> for ScreenshotOptions {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(invocation: &CliInvocation) -> Result<Self> {
        let value = |id: &str| CliArgValue::from((invocation, id)).0;
        let flag = |id: &str| CliFlag::from((invocation, id)).0;
        let non_empty = |key: &str, label: &str| -> Result<Option<String>> {
            match value(key) {
                Some(value) if !value.trim().is_empty() => Ok(Some(value.trim().to_owned())),
                Some(_) => Err(format!("{label} must not be empty").into()),
                None => Ok(None),
            }
        };
        let out = match non_empty("out", "Output path")? {
            Some(value) => {
                let path = PathBuf::from(value);
                let _ = ImageFormat::try_from(path.as_path())?;
                Some(path)
            }
            None => None,
        };
        let (backdrop, wallpaper) = match value("wallpaper") {
            None => (BackdropKind::Os, None),
            Some(raw) => match raw.parse::<BackdropKind>()? {
                BackdropKind::Custom => (BackdropKind::Custom, Some(PathBuf::from(raw.trim()))),
                kind => (kind, None),
            },
        };
        let padding = match value("padding") {
            Some(raw) => raw
                .trim()
                .parse::<u32>()
                .map_err(|_| {
                    format!("Invalid --padding value '{raw}'; expected integer 0..={MAX_PADDING}")
                })?
                .min(MAX_PADDING),
            None => DEFAULT_PADDING,
        };
        let pid = value("pid")
            .map(|raw| {
                raw.trim()
                    .parse::<i32>()
                    .ok()
                    .filter(|&pid| pid > 0)
                    .map(|pid| pid as u32)
                    .ok_or_else(|| {
                        format!(
                            "Invalid --pid value '{raw}'; expected positive PID in 1..={}",
                            i32::MAX
                        )
                    })
            })
            .transpose()?;
        let seed = value("seed")
            .map(|raw| {
                raw.trim().parse::<u64>().map_err(|_| {
                    format!("Invalid --seed value '{raw}'; expected non-negative integer")
                })
            })
            .transpose()?;
        let settle_ms = value("settle-ms")
            .map(|raw| {
                raw.trim()
                    .parse::<u64>()
                    .map(|ms| ms.min(MAX_SETTLE_MS))
                    .map_err(|_| {
                        format!("Invalid --settle-ms value '{raw}'; expected non-negative integer")
                    })
            })
            .transpose()?;
        let no_stage = flag("no-stage");
        Ok(Self {
            out,
            preset: non_empty("preset", "Preset name")?,
            presets_file: non_empty("presets", "Presets catalog path")?.map(PathBuf::from),
            backdrop,
            theme: value("theme")
                .map(str::parse::<BackdropTheme>)
                .transpose()?,
            wallpaper,
            padding,
            app: non_empty("app", "App filter")?.unwrap_or_else(|| DEFAULT_APP.to_owned()),
            pid,
            profile: non_empty("profile", "Profile name")?,
            agent: non_empty("agent", "ACP agent id")?,
            seed,
            settle_ms,
            stage_pages: if no_stage {
                None
            } else {
                value("page")
                    .map(|raw| StagedLayout::try_from(raw).map(|layout| layout.pages))
                    .transpose()?
            },
            no_stage,
        })
    }
}

impl TryFrom<(&ScreenshotOptions, Option<&ScreenshotPreset>)> for ScreenshotRequest {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (options, preset): (&ScreenshotOptions, Option<&ScreenshotPreset>),
    ) -> Result<Self> {
        let output = options
            .out
            .clone()
            .or_else(|| preset.map(|entry| entry.output.clone()))
            .ok_or("Provide --out <PATH>, --preset <NAME>, or --all")?;
        let format = ImageFormat::try_from(output.as_path())?;
        let theme = options
            .theme
            .or_else(|| preset.map(|entry| entry.theme))
            .unwrap_or(BackdropTheme::Dark);
        let stage_pages = if options.no_stage {
            Vec::new()
        } else {
            options
                .stage_pages
                .clone()
                .or_else(|| preset.map(|entry| entry.pages.clone()))
                .unwrap_or_default()
        };
        let conversation = if options.no_stage || options.stage_pages.is_some() {
            None
        } else {
            preset.and_then(|entry| entry.conversation.clone())
        };
        let has_staging = !stage_pages.is_empty() || conversation.is_some();
        let settle_ms = options.settle_ms.unwrap_or(if has_staging {
            DEFAULT_STAGED_SETTLE_MS
        } else {
            DEFAULT_SETTLE_MS
        });
        let arrangement = preset
            .map(|entry| entry.layout)
            .unwrap_or(StageArrangement::Row);
        let name = preset
            .map(|entry| entry.name.clone())
            .unwrap_or_else(|| "custom".to_owned());
        Ok(Self {
            name,
            output,
            format,
            backdrop: options.backdrop,
            theme,
            wallpaper: options.wallpaper.clone(),
            padding: options.padding,
            app: options.app.clone(),
            pid: options.pid,
            profile: options.profile.clone(),
            agent: options.agent.clone(),
            seed: options.seed,
            settle_ms,
            stage_pages,
            conversation,
            arrangement,
        })
    }
}

impl TryFrom<(&ScreenshotOptions, &Path)> for ScreenshotCatalog {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((options, root): (&ScreenshotOptions, &Path)) -> Result<Self> {
        let path = match &options.presets_file {
            Some(path) if path.is_absolute() => path.clone(),
            Some(path) => root.join(path),
            None => root.join(DEFAULT_PRESETS_PATH),
        };
        Self::try_from(path.as_path())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioScreenshotPlan {
    pub list_presets: bool,
    pub all: bool,
    pub options: ScreenshotOptions,
    pub root: PathBuf,
}

impl TryFrom<&CliInvocation> for StudioScreenshotPlan {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(invocation: &CliInvocation) -> Result<Self> {
        let value = |id: &str| CliArgValue::from((invocation, id)).0;
        let flag = |id: &str| CliFlag::from((invocation, id)).0;
        let list_presets = flag("list-presets");
        let all = flag("all");
        if all && value("out").is_some() {
            return Err("Cannot combine --all with --out".into());
        }
        if all && value("page").is_some() {
            return Err("Cannot combine --all with --page".into());
        }
        let options = if list_presets {
            ScreenshotOptions {
                presets_file: value("presets")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from),
                ..ScreenshotOptions::default()
            }
        } else {
            ScreenshotOptions::try_from(invocation)?
        };
        Ok(Self {
            list_presets,
            all,
            options,
            root: PathBuf::new(),
        })
    }
}

impl TryFrom<&StudioScreenshotPlan> for Vec<ScreenshotRequest> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(plan: &StudioScreenshotPlan) -> Result<Self> {
        let root = plan.root.as_path();
        if !plan.all && plan.options.preset.is_none() && plan.options.out.is_some() {
            let req = ScreenshotRequest::try_from((&plan.options, None))?;
            return Ok(vec![ScreenshotRequest::from((&req, root))]);
        }
        let catalog = ScreenshotCatalog::try_from((&plan.options, root))?;
        if plan.all {
            let presets: Vec<&ScreenshotPreset> = catalog
                .presets
                .iter()
                .filter(|preset| preset.batch)
                .collect();
            if presets.is_empty() {
                return Err("Screenshot preset catalog contains no batch presets".into());
            }
            let mut shots = Vec::with_capacity(presets.len());
            for preset in presets {
                let req = ScreenshotRequest::try_from((&plan.options, Some(preset)))?;
                shots.push(ScreenshotRequest::from((&req, root)));
            }
            return Ok(shots);
        }
        let preset = match plan.options.preset.as_deref() {
            Some(name) => {
                let needle = name.trim().to_ascii_lowercase();
                catalog
                    .presets
                    .iter()
                    .find(|preset| preset.name.to_ascii_lowercase() == needle)
                    .ok_or_else(|| {
                        format!(
                            "Unknown screenshot preset '{name}'; run --list-presets to see valid names"
                        )
                    })?
            }
            None => catalog
                .presets
                .first()
                .ok_or("Screenshot preset catalog contains no presets")?,
        };
        let req = ScreenshotRequest::try_from((&plan.options, Some(preset)))?;
        Ok(vec![ScreenshotRequest::from((&req, root))])
    }
}

impl TryFrom<&StudioScreenshotPlan> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(plan: &StudioScreenshotPlan) -> Result<Self> {
        if plan.list_presets {
            let catalog = ScreenshotCatalog::try_from((&plan.options, plan.root.as_path()))?;
            print!("{catalog}");
            return Ok(());
        }
        let shots = Vec::<ScreenshotRequest>::try_from(plan)?;
        let results = Vec::<CaptureFrame>::try_from(ScreenshotBatchCapture(&shots))?;
        for (shot, frame) in shots.iter().zip(results) {
            println!(
                "Captured {} ({}x{} pt, backdrop={}, theme={})",
                shot.output.display(),
                frame.width,
                frame.height,
                shot.backdrop,
                shot.theme
            );
        }
        Ok(())
    }
}

struct ScreenshotBatchCapture<'a>(&'a [ScreenshotRequest]);

impl TryFrom<ScreenshotBatchCapture<'_>> for Vec<CaptureFrame> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(ScreenshotBatchCapture(shots): ScreenshotBatchCapture<'_>) -> Result<Self> {
        let _ = StudioScreenshotSupported::try_from(())?;
        let needs_staging = shots
            .iter()
            .any(|shot| !shot.stage_pages.is_empty() || shot.conversation.is_some());
        let profile = shots.first().and_then(|shot| shot.profile.as_deref());
        let mut session = if needs_staging {
            Some(ScreenshotSession::try_from(profile)?)
        } else {
            None
        };
        let available_agents = session
            .as_ref()
            .map(Vec::<String>::from)
            .unwrap_or_default();
        let batch_seed = shots
            .iter()
            .find_map(|shot| shot.seed)
            .or_else(|| session.as_ref().map(u64::from))
            .unwrap_or(1);
        let mut frames = Vec::with_capacity(shots.len());
        for (index, shot) in shots.iter().enumerate() {
            if let Some(mcp) = session.as_mut() {
                if let Some(conversation) = &shot.conversation {
                    let chosen = AgentChoice::try_from((
                        conversation,
                        shot.agent.as_deref(),
                        available_agents.as_slice(),
                        batch_seed,
                        index,
                    ))?
                    .to_string();
                    let sid = String::try_from(ConversationStageWire {
                        stage: conversation,
                        session: mcp,
                        agent: &chosen,
                    })?;
                    let active_profile = shot.profile.as_deref().unwrap_or(DEFAULT_PROFILE);
                    eprintln!(
                        "vmux dx screenshot: preset '{}' captured from session {} (agent={}, profile={})",
                        shot.name, sid, chosen, active_profile
                    );
                    thread::sleep(Duration::from_millis(shot.settle_ms));
                } else if !shot.stage_pages.is_empty() {
                    let layout = StagedLayout::from(shot);
                    if !bool::try_from(LayoutStageRetry {
                        session: mcp,
                        layout: &layout,
                        timeout_ms: 6_000,
                    })? {
                        eprintln!(
                            "vmux dx screenshot: timed out waiting for {} to finish loading; capturing anyway",
                            shot.output.display()
                        );
                    }
                    thread::sleep(Duration::from_millis(shot.settle_ms));
                }
            }
            frames.push(CapturedScreenshot::try_from(shot)?.0);
        }
        if let Some(mut mcp) = session {
            <()>::try_from(&mut mcp)?;
        }
        Ok(frames)
    }
}

#[cfg(test)]
mod tests;
