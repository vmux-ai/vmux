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
    BackdropKind, BackdropTheme, CaptureFrame, DEFAULT_APP, DEFAULT_PADDING, DEFAULT_PRESETS_PATH,
    DEFAULT_SETTLE_MS, DEFAULT_STAGED_SETTLE_MS, ImageFormat, MAX_PADDING, MAX_SETTLE_MS,
    ScreenshotCatalog, ScreenshotPreset, StageArrangement, StagePage,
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
            move |checkout, _, _, _, _| step.run(checkout),
        ) {
            break;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenshotRequest {
    pub output: PathBuf,
    pub format: ImageFormat,
    pub backdrop: BackdropKind,
    pub theme: BackdropTheme,
    pub wallpaper: Option<PathBuf>,
    pub padding: u32,
    pub app: String,
    pub pid: Option<u32>,
    pub settle_ms: u64,
    pub stage_pages: Vec<StagePage>,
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
        Self {
            output: resolve(&self.output),
            wallpaper: self.wallpaper.as_ref().map(resolve),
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
            settle_ms: None,
            stage_pages: None,
            no_stage: false,
        }
    }
}

impl ScreenshotOptions {
    pub fn from_invocation(invocation: &CliInvocation) -> Result<Self> {
        let out = match invocation.value("out") {
            Some(value) if !value.trim().is_empty() => {
                let path = PathBuf::from(value);
                let _ = ImageFormat::from_path(&path)?;
                Some(path)
            }
            Some(_) => return Err("Output path must not be empty".into()),
            None => None,
        };
        let preset = match invocation.value("preset") {
            Some(value) if !value.trim().is_empty() => Some(value.trim().to_owned()),
            Some(_) => return Err("Preset name must not be empty".into()),
            None => None,
        };
        let presets_file = match invocation.value("presets") {
            Some(value) if !value.trim().is_empty() => Some(PathBuf::from(value.trim())),
            Some(_) => return Err("Presets catalog path must not be empty".into()),
            None => None,
        };
        let theme = match invocation.value("theme") {
            Some(value) => Some(BackdropTheme::parse(value)?),
            None => None,
        };
        let (backdrop, wallpaper) = BackdropKind::parse(invocation.value("wallpaper"))?;
        let padding = parse_clamped_u32(
            invocation.value("padding"),
            DEFAULT_PADDING,
            MAX_PADDING,
            "--padding",
        )?;
        let app = match invocation.value("app") {
            Some(value) if !value.trim().is_empty() => value.trim().to_owned(),
            Some(_) => return Err("App filter must not be empty".into()),
            None => DEFAULT_APP.to_owned(),
        };
        let pid = parse_pid(invocation.value("pid"))?;
        let no_stage = invocation.flag("no-stage");
        let stage_pages = if no_stage {
            None
        } else {
            StagedLayout::parse_explicit_pages(invocation)?
        };
        let settle_ms = match invocation.value("settle-ms") {
            Some(raw) => Some(parse_clamped_u64(
                Some(raw),
                0,
                MAX_SETTLE_MS,
                "--settle-ms",
            )?),
            None => None,
        };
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
            settle_ms,
            stage_pages,
            no_stage,
        })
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
        } else if let Some(pages) = &self.stage_pages {
            pages.clone()
        } else {
            preset.map(|entry| entry.pages.clone()).unwrap_or_default()
        };
        let settle_ms = self.settle_ms.unwrap_or(if stage_pages.is_empty() {
            DEFAULT_SETTLE_MS
        } else {
            DEFAULT_STAGED_SETTLE_MS
        });
        let arrangement = preset
            .map(|entry| entry.layout)
            .unwrap_or(StageArrangement::Row);
        Ok(ScreenshotRequest {
            output,
            format,
            backdrop: self.backdrop,
            theme,
            wallpaper: self.wallpaper.clone(),
            padding: self.padding,
            app: self.app.clone(),
            pid: self.pid,
            settle_ms,
            stage_pages,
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

fn parse_pid(raw: Option<&str>) -> Result<Option<u32>> {
    match raw {
        Some(value) => {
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
        None => Ok(None),
    }
}

fn parse_clamped_u32(raw: Option<&str>, default: u32, max: u32, flag: &str) -> Result<u32> {
    match raw {
        Some(value) => Ok(value
            .trim()
            .parse::<u32>()
            .map_err(|_| format!("Invalid {flag} value '{value}'; expected integer 0..={max}"))?
            .min(max)),
        None => Ok(default),
    }
}

fn parse_clamped_u64(raw: Option<&str>, default: u64, max: u64, flag: &str) -> Result<u64> {
    match raw {
        Some(value) => Ok(value
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("Invalid {flag} value '{value}'; expected non-negative integer"))?
            .min(max)),
        None => Ok(default),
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
        let list_presets = invocation.flag("list-presets");
        let all = invocation.flag("all");
        if all && invocation.value("out").is_some() {
            return Err("Cannot combine --all with --out".into());
        }
        if all && invocation.value("page").is_some() {
            return Err("Cannot combine --all with --page".into());
        }
        let options = if list_presets {
            ScreenshotOptions {
                presets_file: invocation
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

    pub(crate) fn expand_shots(&self, root: &Path) -> Result<Vec<ScreenshotRequest>> {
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

    pub(crate) fn run(&self, checkout: &Checkout) -> Result<()> {
        if self.list_presets {
            let catalog = ScreenshotCatalog::load(&self.options.catalog_path(&checkout.root))?;
            print!("{}", catalog.format_catalog());
            return Ok(());
        }
        let shots = self.expand_shots(&checkout.root)?;
        let results = Self::capture_batch(&shots)?;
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

    #[cfg(target_os = "macos")]
    fn capture_batch(shots: &[ScreenshotRequest]) -> Result<Vec<CaptureFrame>> {
        let needs_staging = shots.iter().any(|shot| !shot.stage_pages.is_empty());
        let mut session = if needs_staging {
            Some(session::ScreenshotSession::connect()?)
        } else {
            None
        };
        let mut frames = Vec::with_capacity(shots.len());
        for shot in shots {
            if let Some(mcp) = session.as_mut()
                && !shot.stage_pages.is_empty()
            {
                if !mcp.stage(&shot.staged_layout(), 6_000)? {
                    eprintln!(
                        "vmux dx screenshot: timed out waiting for {} to finish loading; capturing anyway",
                        shot.output.display()
                    );
                }
                thread::sleep(Duration::from_millis(shot.settle_ms));
            }
            frames.push(MacosCapture::run(shot)?);
        }
        if let Some(mut mcp) = session {
            mcp.restore()?;
        }
        Ok(frames)
    }

    #[cfg(not(target_os = "macos"))]
    fn capture_batch(_shots: &[ScreenshotRequest]) -> Result<Vec<CaptureFrame>> {
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::OsString;

    use serde_json::{Value, json};

    use super::*;

    fn invocation(pairs: &[(&str, &str)]) -> CliInvocation {
        let mut arguments = BTreeMap::new();
        for (key, value) in pairs {
            arguments.insert((*key).to_owned(), vec![OsString::from(value)]);
        }
        CliInvocation {
            command: "dx.checks.screenshot".into(),
            arguments,
        }
    }

    fn sample_catalog_dir() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let website = dir.path().join("website");
        std::fs::create_dir_all(&website).unwrap();
        std::fs::write(
            website.join("screenshots.ron"),
            r#"(
                presets: [
                    (name: "hero", output: "out/hero.jpg", theme: Dark, pages: [], batch: false, layout: Row),
                    (name: "split", output: "out/split.png", theme: Dark, pages: [(url: "https://example.com/"), (url: "vmux://a/")], batch: true, layout: Row),
                    (name: "grid", output: "out/grid.png", theme: Light, pages: [(url: "https://example.com/"), (url: "vmux://a/"), (url: "vmux://terminal/", kind: "terminal")], batch: true, layout: PrimaryWithColumn),
                ],
            )"#,
        )
        .unwrap();
        dir
    }

    #[test]
    fn resolves_catalog_presets_standalone_output_and_overrides() {
        let dir = sample_catalog_dir();

        let default_step = StudioScreenshotStep::from_invocation(&invocation(&[])).unwrap();
        let default_shots = default_step.expand_shots(dir.path()).unwrap();
        assert_eq!(default_shots.len(), 1);
        assert_eq!(default_shots[0].output, dir.path().join("out/hero.jpg"));
        assert_eq!(default_shots[0].format, ImageFormat::Jpeg);
        assert_eq!(default_shots[0].backdrop, BackdropKind::Os);
        assert_eq!(default_shots[0].theme, BackdropTheme::Dark);
        assert_eq!(default_shots[0].padding, DEFAULT_PADDING);
        assert_eq!(default_shots[0].settle_ms, DEFAULT_SETTLE_MS);
        assert!(default_shots[0].stage_pages.is_empty());

        let split_step =
            StudioScreenshotStep::from_invocation(&invocation(&[("preset", "split")])).unwrap();
        let split_shots = split_step.expand_shots(dir.path()).unwrap();
        assert_eq!(split_shots[0].output, dir.path().join("out/split.png"));
        assert_eq!(split_shots[0].settle_ms, DEFAULT_STAGED_SETTLE_MS);
        assert_eq!(
            split_shots[0].stage_pages,
            vec![
                StagePage::browser("https://example.com/"),
                StagePage::browser("vmux://a/"),
            ]
        );

        let unstaged = StudioScreenshotStep::from_invocation(&invocation(&[
            ("preset", "split"),
            ("no-stage", "true"),
        ]))
        .unwrap()
        .expand_shots(dir.path())
        .unwrap();
        assert!(unstaged[0].stage_pages.is_empty());
        assert_eq!(unstaged[0].settle_ms, DEFAULT_SETTLE_MS);

        let empty_dir = tempfile::tempdir().unwrap();
        let standalone = StudioScreenshotStep::from_invocation(&invocation(&[
            ("out", "custom/shot.JPEG"),
            ("wallpaper", "assets/bg.png"),
            ("padding", "999"),
            ("page", "https://example.com/, terminal=vmux://terminal/"),
        ]))
        .unwrap()
        .expand_shots(empty_dir.path())
        .unwrap();
        assert_eq!(standalone[0].backdrop, BackdropKind::Custom);
        assert_eq!(
            standalone[0].wallpaper,
            Some(empty_dir.path().join("assets/bg.png"))
        );
        assert_eq!(standalone[0].padding, MAX_PADDING);
        assert_eq!(
            standalone[0].stage_pages,
            vec![
                StagePage::browser("https://example.com/"),
                StagePage {
                    url: "vmux://terminal/".into(),
                    kind: "terminal".into(),
                },
            ]
        );

        let all_shots = StudioScreenshotStep::from_invocation(&invocation(&[("all", "true")]))
            .unwrap()
            .expand_shots(dir.path())
            .unwrap();
        assert_eq!(all_shots.len(), 2);
        assert_eq!(all_shots[0].output, dir.path().join("out/split.png"));
        assert_eq!(
            all_shots[1].arrangement,
            StageArrangement::PrimaryWithColumn
        );
        assert_eq!(all_shots[1].theme, BackdropTheme::Light);

        let fast_all = StudioScreenshotStep::from_invocation(&invocation(&[
            ("all", "true"),
            ("settle-ms", "300"),
        ]))
        .unwrap()
        .expand_shots(dir.path())
        .unwrap();
        assert!(fast_all.iter().all(|shot| shot.settle_ms == 300));

        assert!(
            StudioScreenshotStep::from_invocation(&invocation(&[
                ("all", "true"),
                ("out", "single.png"),
            ]))
            .is_err()
        );
        assert!(
            StudioScreenshotStep::from_invocation(&invocation(&[("out", "shot.bmp")])).is_err()
        );
        assert!(
            StudioScreenshotStep::from_invocation(&invocation(&[("preset", "nope")]))
                .unwrap()
                .expand_shots(dir.path())
                .is_err()
        );
        assert_eq!(
            ScreenshotOptions::from_invocation(&invocation(&[("pid", "4242")]))
                .unwrap()
                .pid,
            Some(4242)
        );
        assert!(ScreenshotOptions::from_invocation(&invocation(&[("pid", "0")])).is_err());
        assert!(ScreenshotOptions::from_invocation(&invocation(&[("pid", "2147483648")])).is_err());
    }

    #[test]
    fn builds_staged_layouts_for_fallback_and_anchored_tabs() {
        let original = json!({
            "tabs": [
                {
                    "id": "tab:1",
                    "name": "Work",
                    "is_active": true,
                    "root": { "kind": "split", "direction": "row", "children": [] }
                }
            ],
            "focused": { "tab": "tab:1" }
        });
        let staged = StagedLayout {
            arrangement: StageArrangement::PrimaryWithColumn,
            pages: vec![
                StagePage::browser("https://example.com/"),
                StagePage::browser("vmux://a/"),
                StagePage {
                    url: "vmux://terminal/".into(),
                    kind: "terminal".into(),
                },
            ],
        }
        .build(&original)
        .unwrap();
        let tabs = staged["tabs"].as_array().unwrap();
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0]["is_active"], false);
        assert_eq!(tabs[1]["name"], STAGED_TAB_NAME);
        assert_eq!(tabs[1]["is_active"], true);
        assert_valid_staged_node(&tabs[1]["root"]);

        let live = json!({
            "tabs": [{
                "id": "tab:1",
                "name": "",
                "is_active": true,
                "root": {
                    "kind": "split",
                    "id": "split:2",
                    "direction": "row",
                    "flex_weights": [1.0],
                    "children": [{
                        "kind": "pane",
                        "id": "pane:3",
                        "is_zoomed": false,
                        "stacks": [{ "id": "stack:4", "url": "https://example.com/", "kind": "browser", "is_loading": false }]
                    }]
                }
            }],
            "focused": { "tab": "tab:1", "pane": "pane:3", "stack": "stack:4" }
        });
        assert_eq!(
            StagedLayout::anchor_url(&live).as_deref(),
            Some("https://example.com/")
        );
        assert!(!StagedLayout::is_loading(&live));

        let anchored_http = StagedLayout {
            arrangement: StageArrangement::Row,
            pages: vec![
                StagePage::browser("https://example.com/"),
                StagePage::browser("vmux://a/"),
            ],
        };
        assert_eq!(anchored_http.navigate_url(), Some("https://example.com/"));
        let built_http = anchored_http.build(&live).unwrap();
        assert_eq!(built_http["tabs"].as_array().unwrap().len(), 1);
        assert_eq!(built_http["tabs"][0]["root"]["id"], "split:2");
        assert_eq!(built_http["tabs"][0]["root"]["children"][0]["id"], "pane:3");
        assert_eq!(
            built_http["tabs"][0]["root"]["children"][1]["stacks"][0]["url"],
            "vmux://a/"
        );

        let single_vmux = StagedLayout {
            arrangement: StageArrangement::Row,
            pages: vec![StagePage::browser("vmux://single/")],
        }
        .build(&live)
        .unwrap();
        assert_eq!(
            single_vmux["tabs"][0]["root"]["children"][0]["id"],
            "pane:3"
        );
        assert_eq!(
            single_vmux["tabs"][0]["root"]["children"][1]["is_zoomed"],
            true
        );

        let multi_vmux = StagedLayout {
            arrangement: StageArrangement::Row,
            pages: vec![
                StagePage::browser("vmux://a/"),
                StagePage::browser("vmux://b/"),
            ],
        }
        .build(&live)
        .unwrap();
        assert_eq!(
            multi_vmux["tabs"][0]["root"]["flex_weights"],
            json!([0.0, 1.0, 1.0])
        );
    }

    fn assert_valid_staged_node(node: &Value) {
        match node["kind"].as_str() {
            Some("split") => {
                for child in node["children"].as_array().unwrap() {
                    assert_valid_staged_node(child);
                }
            }
            Some("pane") => {
                let stacks = node["stacks"].as_array().unwrap();
                assert!(!stacks.is_empty());
                for stack in stacks {
                    let url = stack["url"].as_str().unwrap();
                    let kind = stack["kind"].as_str().unwrap();
                    assert!(!url.is_empty());
                    assert!(matches!(kind, "browser" | "terminal"));
                }
            }
            other => panic!("unexpected node kind: {other:?}"),
        }
    }

    #[test]
    fn clamps_capture_frame_and_formats_catalog() {
        let display = CaptureFrame {
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
        };
        let centered = CaptureFrame {
            x: 200,
            y: 150,
            width: 1000,
            height: 600,
        };
        assert_eq!(
            CaptureFrame::frame_window(centered, display, 72).unwrap(),
            CaptureFrame {
                x: 128,
                y: 78,
                width: 1144,
                height: 744,
            }
        );
        assert_eq!(
            CaptureFrame::frame_window(centered, display, DEFAULT_PADDING).unwrap(),
            centered
        );

        let dir = sample_catalog_dir();
        let catalog = ScreenshotCatalog::load(&dir.path().join(DEFAULT_PRESETS_PATH)).unwrap();
        let rendered = catalog.format_catalog();
        assert!(rendered.contains("hero"));
        assert!(rendered.contains("out/split.png"));
        assert!(rendered.contains("out/grid.png"));
        assert!(CaptureFrame::parse_line("FRAME 128 78 1144 744").is_ok());
        assert!(CaptureFrame::parse_line("FRAME 0 0 0 100").is_err());
    }
}
