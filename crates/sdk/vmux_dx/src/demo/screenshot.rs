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

impl ScreenshotRequest {
    pub fn resolve_paths(&self, root: &Path) -> Self {
        let resolve = |path: &PathBuf| {
            if path.is_absolute() {
                path.clone()
            } else {
                root.join(path)
            }
        };
        let conversation = self.conversation.as_ref().map(|stage| ConversationStage {
            cwd: stage.cwd.as_ref().map(resolve),
            ..stage.clone()
        });
        Self {
            output: resolve(&self.output),
            wallpaper: self.wallpaper.as_ref().map(resolve),
            conversation,
            ..self.clone()
        }
    }

    pub fn staged_layout(&self) -> StagedLayout {
        StagedLayout {
            arrangement: self.arrangement,
            pages: self.stage_pages.clone(),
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
        let out = non_empty("out", "Output path")?
            .map(|value| -> Result<PathBuf> {
                let path = PathBuf::from(value);
                let _ = ImageFormat::from_path(&path)?;
                Ok(path)
            })
            .transpose()?;
        let preset = non_empty("preset", "Preset name")?;
        let presets_file = non_empty("presets", "Presets catalog path")?.map(PathBuf::from);
        let theme = value("theme").map(BackdropTheme::parse).transpose()?;
        let (backdrop, wallpaper) = BackdropKind::parse(value("wallpaper"))?;
        let padding = match value("padding") {
            Some(value) => value
                .trim()
                .parse::<u32>()
                .map_err(|_| {
                    format!("Invalid --padding value '{value}'; expected integer 0..={MAX_PADDING}")
                })?
                .min(MAX_PADDING),
            None => DEFAULT_PADDING,
        };
        let app = non_empty("app", "App filter")?.unwrap_or_else(|| DEFAULT_APP.to_owned());
        let pid = match value("pid") {
            Some(value) => {
                let parsed = value
                    .trim()
                    .parse::<i32>()
                    .ok()
                    .filter(|&pid| pid > 0)
                    .ok_or_else(|| {
                        format!(
                            "Invalid --pid value '{value}'; expected positive PID in 1..={}",
                            i32::MAX
                        )
                    })?;
                Some(parsed as u32)
            }
            None => None,
        };
        let profile = non_empty("profile", "Profile name")?;
        let agent = non_empty("agent", "ACP agent id")?;
        let seed = value("seed")
            .map(|raw| {
                raw.trim().parse::<u64>().map_err(|_| {
                    format!("Invalid --seed value '{raw}'; expected non-negative integer")
                })
            })
            .transpose()?;
        let no_stage = flag("no-stage");
        let stage_pages = if no_stage {
            None
        } else {
            StagedLayout::parse_explicit_pages(invocation)?
        };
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
        Ok(Self {
            out,
            preset,
            presets_file,
            backdrop,
            theme,
            wallpaper,
            padding,
            app,
            pid,
            profile,
            agent,
            seed,
            settle_ms,
            stage_pages,
            no_stage,
        })
    }
}

impl ScreenshotOptions {
    pub fn build_request(&self, preset: Option<&ScreenshotPreset>) -> Result<ScreenshotRequest> {
        let output = self
            .out
            .clone()
            .or_else(|| preset.map(|entry| entry.output.clone()))
            .ok_or("Provide --out <PATH>, --preset <NAME>, or --all")?;
        let format = ImageFormat::from_path(&output)?;
        let theme = self
            .theme
            .or_else(|| preset.map(|entry| entry.theme))
            .unwrap_or(BackdropTheme::Dark);
        let stage_pages = if self.no_stage {
            Vec::new()
        } else {
            self.stage_pages
                .clone()
                .or_else(|| preset.map(|entry| entry.pages.clone()))
                .unwrap_or_default()
        };
        let conversation = if self.no_stage || self.stage_pages.is_some() {
            None
        } else {
            preset.and_then(|entry| entry.conversation.clone())
        };
        let has_staging = !stage_pages.is_empty() || conversation.is_some();
        let settle_ms = self.settle_ms.unwrap_or(if has_staging {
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
        Ok(ScreenshotRequest {
            name,
            output,
            format,
            backdrop: self.backdrop,
            theme,
            wallpaper: self.wallpaper.clone(),
            padding: self.padding,
            app: self.app.clone(),
            pid: self.pid,
            profile: self.profile.clone(),
            agent: self.agent.clone(),
            seed: self.seed,
            settle_ms,
            stage_pages,
            conversation,
            arrangement,
        })
    }

    pub fn catalog_path(&self, root: &Path) -> PathBuf {
        match &self.presets_file {
            Some(path) if path.is_absolute() => path.clone(),
            Some(path) => root.join(path),
            None => root.join(DEFAULT_PRESETS_PATH),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioScreenshotPlan {
    pub list_presets: bool,
    pub all: bool,
    pub options: ScreenshotOptions,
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
        })
    }
}

impl StudioScreenshotPlan {
    pub fn expand_shots(&self, root: &Path) -> Result<Vec<ScreenshotRequest>> {
        if !self.all && self.options.preset.is_none() && self.options.out.is_some() {
            return Ok(vec![self.options.build_request(None)?.resolve_paths(root)]);
        }
        let catalog = ScreenshotCatalog::load(&self.options.catalog_path(root))?;
        if self.all {
            let presets = catalog.batch_presets();
            if presets.is_empty() {
                return Err("Screenshot preset catalog contains no batch presets".into());
            }
            let mut shots = Vec::with_capacity(presets.len());
            for preset in presets {
                shots.push(
                    self.options
                        .build_request(Some(preset))?
                        .resolve_paths(root),
                );
            }
            return Ok(shots);
        }
        let preset = match self.options.preset.as_deref() {
            Some(name) => catalog.find(name)?,
            None => catalog.first()?,
        };
        Ok(vec![
            self.options
                .build_request(Some(preset))?
                .resolve_paths(root),
        ])
    }

    pub fn run(&self, root: &Path) -> Result<()> {
        if self.list_presets {
            let catalog = ScreenshotCatalog::load(&self.options.catalog_path(root))?;
            print!("{}", catalog.format_catalog());
            return Ok(());
        }
        let shots = self.expand_shots(root)?;
        let results = ScreenshotBatchCapture(&shots).run()?;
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

impl ScreenshotBatchCapture<'_> {
    fn run(self) -> Result<Vec<CaptureFrame>> {
        let _ = StudioScreenshotSupported::try_from(())?;
        let shots = self.0;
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
                    let chosen = conversation.resolve_agent(
                        shot.agent.as_deref(),
                        &available_agents,
                        batch_seed,
                        index,
                    )?;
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
                    let layout = shot.staged_layout();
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
