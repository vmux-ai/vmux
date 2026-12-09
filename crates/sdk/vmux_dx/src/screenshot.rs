use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::thread;
#[cfg(target_os = "macos")]
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

#[cfg(target_os = "macos")]
use crate::driver::screenshot::MacosCapture;
use crate::host_steps::{NativeReady, NativeRunner};
use crate::repository::Checkout;
use crate::{ExecutionSet, Result, Step};

pub use self::preset::{
    AgentChoice, BackdropKind, BackdropTheme, CaptureFrame, CaptureTrigger, ConversationStage,
    DEFAULT_APP, DEFAULT_CONVERSATION_TIMEOUT_MS, DEFAULT_PADDING, DEFAULT_PRESETS_PATH,
    DEFAULT_PROFILE, DEFAULT_SETTLE_MS, DEFAULT_STAGED_SETTLE_MS, ImageFormat, MAX_PADDING,
    MAX_SETTLE_MS, ScreenshotCatalog, ScreenshotPreset, StageArrangement, StagePage,
};
pub use self::stage::{STAGED_TAB_NAME, StagedLayout};

mod preset;
#[cfg(target_os = "macos")]
mod session;
mod stage;

pub(crate) struct ScreenshotPlugin;

impl bevy_app::Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, run.in_set(ExecutionSet::RunNative));
    }
}

fn run(steps: NativeReady<StudioScreenshotStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let step = step.clone();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Capture studio screenshot",
            move |checkout, _, _, _, _| StudioScreenshotStepOps(&step).run(checkout),
        ) {
            break;
        }
    }
}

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

impl ScreenshotOptions {
    pub fn from_invocation(invocation: &CliInvocation) -> Result<Self> {
        ScreenshotOptionParser(invocation).parse()
    }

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

struct ScreenshotOptionParser<'a>(&'a CliInvocation);

impl ScreenshotOptionParser<'_> {
    fn parse(&self) -> Result<ScreenshotOptions> {
        let out = self
            .non_empty("out", "Output path")?
            .map(|value| -> Result<PathBuf> {
                let path = PathBuf::from(value);
                let _ = ImageFormat::from_path(&path)?;
                Ok(path)
            })
            .transpose()?;
        let preset = self.non_empty("preset", "Preset name")?;
        let presets_file = self
            .non_empty("presets", "Presets catalog path")?
            .map(PathBuf::from);
        let theme = vmux_ecs::cli::CliInvocationOps(self.0)
            .value("theme")
            .map(BackdropTheme::parse)
            .transpose()?;
        let (backdrop, wallpaper) =
            BackdropKind::parse(vmux_ecs::cli::CliInvocationOps(self.0).value("wallpaper"))?;
        let numbers = NumericFlagParser(self.0);
        let padding = numbers.clamped_u32("padding", DEFAULT_PADDING, MAX_PADDING, "--padding")?;
        let app = self
            .non_empty("app", "App filter")?
            .unwrap_or_else(|| DEFAULT_APP.to_owned());
        let pid = numbers.pid()?;
        let profile = self.non_empty("profile", "Profile name")?;
        let agent = self.non_empty("agent", "ACP agent id")?;
        let seed = vmux_ecs::cli::CliInvocationOps(self.0)
            .value("seed")
            .map(|raw| NumericFlagParser::parse_u64(raw, u64::MAX, "--seed"))
            .transpose()?;
        let no_stage = vmux_ecs::cli::CliInvocationOps(self.0).flag("no-stage");
        let stage_pages = if no_stage {
            None
        } else {
            StagedLayout::parse_explicit_pages(self.0)?
        };
        let settle_ms = vmux_ecs::cli::CliInvocationOps(self.0)
            .value("settle-ms")
            .map(|raw| NumericFlagParser::parse_u64(raw, MAX_SETTLE_MS, "--settle-ms"))
            .transpose()?;
        Ok(ScreenshotOptions {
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

    fn non_empty(&self, key: &str, label: &str) -> Result<Option<String>> {
        match vmux_ecs::cli::CliInvocationOps(self.0).value(key) {
            Some(value) if !value.trim().is_empty() => Ok(Some(value.trim().to_owned())),
            Some(_) => Err(format!("{label} must not be empty").into()),
            None => Ok(None),
        }
    }
}

struct NumericFlagParser<'a>(&'a CliInvocation);

impl NumericFlagParser<'_> {
    fn pid(&self) -> Result<Option<u32>> {
        let Some(value) = vmux_ecs::cli::CliInvocationOps(self.0).value("pid") else {
            return Ok(None);
        };
        let pid = value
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
        Ok(Some(pid as u32))
    }

    fn clamped_u32(&self, key: &str, default: u32, max: u32, flag: &str) -> Result<u32> {
        match vmux_ecs::cli::CliInvocationOps(self.0).value(key) {
            Some(value) => Ok(value
                .trim()
                .parse::<u32>()
                .map_err(|_| format!("Invalid {flag} value '{value}'; expected integer 0..={max}"))?
                .min(max)),
            None => Ok(default),
        }
    }

    fn parse_u64(value: &str, max: u64, flag: &str) -> Result<u64> {
        Ok(value
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("Invalid {flag} value '{value}'; expected non-negative integer"))?
            .min(max))
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(Step)]
pub(crate) struct StudioScreenshotStep {
    pub(crate) list_presets: bool,
    pub(crate) all: bool,
    pub(crate) options: ScreenshotOptions,
}

impl StudioScreenshotStep {
    pub(crate) fn from_invocation(invocation: &CliInvocation) -> Result<Self> {
        let list_presets = vmux_ecs::cli::CliInvocationOps(invocation).flag("list-presets");
        let all = vmux_ecs::cli::CliInvocationOps(invocation).flag("all");
        if all
            && vmux_ecs::cli::CliInvocationOps(invocation)
                .value("out")
                .is_some()
        {
            return Err("Cannot combine --all with --out".into());
        }
        if all
            && vmux_ecs::cli::CliInvocationOps(invocation)
                .value("page")
                .is_some()
        {
            return Err("Cannot combine --all with --page".into());
        }
        let options = if list_presets {
            ScreenshotOptions {
                presets_file: vmux_ecs::cli::CliInvocationOps(invocation)
                    .value("presets")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from),
                ..ScreenshotOptions::default()
            }
        } else {
            ScreenshotOptions::from_invocation(invocation)?
        };
        Ok(Self {
            list_presets,
            all,
            options,
        })
    }
}

pub(crate) struct StudioScreenshotStepOps<'a>(pub(crate) &'a StudioScreenshotStep);

impl StudioScreenshotStepOps<'_> {
    pub(crate) fn expand_shots(&self, root: &Path) -> Result<Vec<ScreenshotRequest>> {
        if !self.0.all && self.0.options.preset.is_none() && self.0.options.out.is_some() {
            return Ok(vec![
                self.0.options.build_request(None)?.resolve_paths(root),
            ]);
        }
        let catalog = ScreenshotCatalog::load(&self.0.options.catalog_path(root))?;
        if self.0.all {
            let presets = catalog.batch_presets();
            if presets.is_empty() {
                return Err("Screenshot preset catalog contains no batch presets".into());
            }
            let mut shots = Vec::with_capacity(presets.len());
            for preset in presets {
                shots.push(
                    self.0
                        .options
                        .build_request(Some(preset))?
                        .resolve_paths(root),
                );
            }
            return Ok(shots);
        }
        let preset = match self.0.options.preset.as_deref() {
            Some(name) => catalog.find(name)?,
            None => catalog.first()?,
        };
        Ok(vec![
            self.0
                .options
                .build_request(Some(preset))?
                .resolve_paths(root),
        ])
    }

    pub(crate) fn run(&self, checkout: &Checkout) -> Result<()> {
        if self.0.list_presets {
            let catalog = ScreenshotCatalog::load(&self.0.options.catalog_path(&checkout.root))?;
            print!("{}", catalog.format_catalog());
            return Ok(());
        }
        let shots = self.expand_shots(&checkout.root)?;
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
    #[cfg(target_os = "macos")]
    fn run(self) -> Result<Vec<CaptureFrame>> {
        let shots = self.0;
        let needs_staging = shots
            .iter()
            .any(|shot| !shot.stage_pages.is_empty() || shot.conversation.is_some());
        let profile = shots.first().and_then(|shot| shot.profile.as_deref());
        let mut session = if needs_staging {
            Some(session::ScreenshotSession::connect(profile)?)
        } else {
            None
        };
        let available_agents = session
            .as_ref()
            .map(session::ScreenshotSession::available_acp_agents)
            .unwrap_or_default();
        let batch_seed = shots
            .iter()
            .find_map(|shot| shot.seed)
            .or_else(|| {
                session
                    .as_ref()
                    .map(session::ScreenshotSession::default_seed)
            })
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
                    let sid = mcp.stage_conversation(conversation, &chosen)?;
                    let active_profile = shot.profile.as_deref().unwrap_or(DEFAULT_PROFILE);
                    eprintln!(
                        "vmux dx screenshot: preset '{}' captured from session {} (agent={}, profile={})",
                        shot.name, sid, chosen, active_profile
                    );
                    thread::sleep(Duration::from_millis(shot.settle_ms));
                } else if !shot.stage_pages.is_empty() {
                    if !mcp.stage(&shot.staged_layout(), 6_000)? {
                        eprintln!(
                            "vmux dx screenshot: timed out waiting for {} to finish loading; capturing anyway",
                            shot.output.display()
                        );
                    }
                    thread::sleep(Duration::from_millis(shot.settle_ms));
                }
            }
            frames.push(MacosCapture::run(shot)?);
        }
        if let Some(mut mcp) = session {
            mcp.restore()?;
        }
        Ok(frames)
    }

    #[cfg(not(target_os = "macos"))]
    fn run(self) -> Result<Vec<CaptureFrame>> {
        let _ = self.0;
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }
}

#[cfg(test)]
mod tests;
