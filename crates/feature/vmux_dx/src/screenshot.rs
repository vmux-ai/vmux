use std::path::{Path, PathBuf};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

use crate::driver::screenshot::StudioScreenshotDriver;
use crate::host_steps::{NativeReady, NativeRunner};
use crate::repository::Checkout;
use crate::{ExecutionSet, Result, Step};

pub use self::preset::{
    BackdropKind, BackdropTheme, CaptureFrame, DEFAULT_APP, DEFAULT_PADDING, DEFAULT_SETTLE_MS,
    DEFAULT_STAGED_SETTLE_MS, ImageFormat, MAX_PADDING, MAX_SETTLE_MS, ScreenshotPreset,
};
pub use self::stage::{STAGED_TAB_NAME, StagedLayout};

mod preset;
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
    pub preset: ScreenshotPreset,
    pub output: PathBuf,
    pub format: ImageFormat,
    pub backdrop: BackdropKind,
    pub theme: BackdropTheme,
    pub wallpaper: Option<PathBuf>,
    pub padding: u32,
    pub app: String,
    pub pid: Option<u32>,
    pub settle_ms: u64,
    pub explicit_settle_ms: bool,
    pub stage_urls: Vec<String>,
}

impl Default for ScreenshotRequest {
    fn default() -> Self {
        let preset = ScreenshotPreset::Hero;
        Self {
            preset,
            output: PathBuf::from(preset.default_output()),
            format: ImageFormat::Jpeg,
            backdrop: BackdropKind::Os,
            theme: preset.default_theme(),
            wallpaper: None,
            padding: DEFAULT_PADDING,
            app: DEFAULT_APP.to_owned(),
            pid: None,
            settle_ms: DEFAULT_SETTLE_MS,
            explicit_settle_ms: false,
            stage_urls: Vec::new(),
        }
    }
}

impl ScreenshotRequest {
    pub fn from_invocation(invocation: &CliInvocation) -> Result<Self> {
        let preset = match invocation.value("preset") {
            Some(value) => ScreenshotPreset::parse(value)?,
            None => ScreenshotPreset::Hero,
        };
        let output = match invocation.value("out") {
            Some(value) if !value.trim().is_empty() => PathBuf::from(value),
            Some(_) => return Err("Output path must not be empty".into()),
            None => PathBuf::from(preset.default_output()),
        };
        let format = ImageFormat::from_path(&output)?;
        let theme = match invocation.value("theme") {
            Some(value) => BackdropTheme::parse(value)?,
            None => preset.default_theme(),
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
        let stage_urls = StagedLayout::parse_urls(preset, invocation)?;
        let default_settle = if stage_urls.is_empty() {
            DEFAULT_SETTLE_MS
        } else {
            DEFAULT_STAGED_SETTLE_MS
        };
        let raw_settle = invocation.value("settle-ms");
        let settle_ms =
            parse_clamped_u64(raw_settle, default_settle, MAX_SETTLE_MS, "--settle-ms")?;
        Ok(Self {
            preset,
            output,
            format,
            backdrop,
            theme,
            wallpaper,
            padding,
            app,
            pid,
            settle_ms,
            explicit_settle_ms: raw_settle.is_some(),
            stage_urls,
        })
    }

    pub fn for_preset(&self, preset: ScreenshotPreset, no_stage: bool) -> Result<Self> {
        let output = PathBuf::from(preset.default_output());
        let format = ImageFormat::from_path(&output)?;
        let stage_urls = if no_stage {
            Vec::new()
        } else {
            preset
                .default_stage_urls()
                .iter()
                .map(|url| (*url).to_owned())
                .collect()
        };
        let settle_ms = if self.explicit_settle_ms {
            self.settle_ms
        } else if stage_urls.is_empty() {
            DEFAULT_SETTLE_MS
        } else {
            DEFAULT_STAGED_SETTLE_MS
        };
        Ok(Self {
            preset,
            output,
            format,
            settle_ms,
            stage_urls,
            ..self.clone()
        })
    }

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
            preset: self.preset,
            urls: self.stage_urls.clone(),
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
    pub(crate) no_stage: bool,
    pub(crate) request: ScreenshotRequest,
}

impl StudioScreenshotStep {
    pub(crate) fn from_invocation(invocation: &CliInvocation) -> Result<Self> {
        if invocation.flag("list-presets") {
            return Ok(Self {
                list_presets: true,
                all: false,
                no_stage: false,
                request: ScreenshotRequest::default(),
            });
        }
        let all = invocation.flag("all");
        let no_stage = invocation.flag("no-stage");
        if all && invocation.value("out").is_some() {
            return Err("Cannot combine --all with --out".into());
        }
        if all && invocation.value("page").is_some() {
            return Err("Cannot combine --all with --page".into());
        }
        Ok(Self {
            list_presets: false,
            all,
            no_stage,
            request: ScreenshotRequest::from_invocation(invocation)?,
        })
    }

    pub(crate) fn expand_shots(&self, root: &Path) -> Result<Vec<ScreenshotRequest>> {
        if !self.all {
            return Ok(vec![self.request.resolve_paths(root)]);
        }
        let mut shots = Vec::with_capacity(ScreenshotPreset::PAGES.len());
        for preset in ScreenshotPreset::PAGES {
            shots.push(
                self.request
                    .for_preset(preset, self.no_stage)?
                    .resolve_paths(root),
            );
        }
        Ok(shots)
    }

    pub(crate) fn run(&self, checkout: &Checkout) -> Result<()> {
        if self.list_presets {
            print!("{}", ScreenshotPreset::format_catalog());
            return Ok(());
        }
        let shots = self.expand_shots(&checkout.root)?;
        let results = StudioScreenshotDriver::capture_batch(&shots)?;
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

    #[test]
    fn resolves_default_os_wallpaper_and_page_presets() {
        let default_req = ScreenshotRequest::from_invocation(&invocation(&[])).unwrap();
        assert_eq!(default_req.preset, ScreenshotPreset::Hero);
        assert_eq!(
            default_req.output,
            PathBuf::from("website/public/vmux-demo.jpg")
        );
        assert_eq!(default_req.format, ImageFormat::Jpeg);
        assert_eq!(default_req.backdrop, BackdropKind::Os);
        assert_eq!(default_req.theme, BackdropTheme::Dark);
        assert_eq!(default_req.padding, DEFAULT_PADDING);
        assert_eq!(default_req.settle_ms, DEFAULT_SETTLE_MS);
        assert!(default_req.stage_urls.is_empty());

        let browser =
            ScreenshotRequest::from_invocation(&invocation(&[("preset", "browser-shared")]))
                .unwrap();
        assert_eq!(
            browser.output,
            PathBuf::from("website/public/screenshots/browser-shared.png")
        );
        assert_eq!(browser.backdrop, BackdropKind::Os);
        assert_eq!(browser.settle_ms, DEFAULT_STAGED_SETTLE_MS);
        assert_eq!(
            browser.stage_urls,
            vec!["https://vmux.ai/", "vmux://sessions/"]
        );

        let unstaged = ScreenshotRequest::from_invocation(&invocation(&[
            ("preset", "browser-shared"),
            ("no-stage", "true"),
        ]))
        .unwrap();
        assert!(unstaged.stage_urls.is_empty());
        assert_eq!(unstaged.settle_ms, DEFAULT_SETTLE_MS);
    }

    #[test]
    fn parses_wallpaper_sources_page_overrides_and_batch_expansion() {
        let grad = ScreenshotRequest::from_invocation(&invocation(&[
            ("wallpaper", "gradient"),
            ("theme", "light"),
            ("page", "vmux://projects/, vmux://terminal/"),
        ]))
        .unwrap();
        assert_eq!(grad.backdrop, BackdropKind::Gradient);
        assert_eq!(grad.wallpaper, None);
        assert_eq!(grad.theme, BackdropTheme::Light);
        assert_eq!(
            grad.stage_urls,
            vec!["vmux://projects/", "vmux://terminal/"]
        );

        let custom = ScreenshotRequest::from_invocation(&invocation(&[
            ("out", "custom/shot.JPEG"),
            ("wallpaper", "assets/bg.png"),
            ("padding", "999"),
        ]))
        .unwrap();
        assert_eq!(custom.backdrop, BackdropKind::Custom);
        assert_eq!(custom.wallpaper, Some(PathBuf::from("assets/bg.png")));
        assert_eq!(custom.padding, MAX_PADDING);

        let all_step =
            StudioScreenshotStep::from_invocation(&invocation(&[("all", "true")])).unwrap();
        let shots = all_step.expand_shots(Path::new("/repo")).unwrap();
        assert_eq!(shots.len(), ScreenshotPreset::PAGES.len());
        assert_eq!(
            shots[0].output,
            PathBuf::from("/repo/website/public/screenshots/workspace-overview.png")
        );
        assert!(shots.iter().all(|shot| shot.backdrop == BackdropKind::Os));
        assert!(shots.iter().all(|shot| !shot.stage_urls.is_empty()));
        assert!(
            shots
                .iter()
                .all(|shot| shot.settle_ms == DEFAULT_STAGED_SETTLE_MS)
        );

        let fast_all = StudioScreenshotStep::from_invocation(&invocation(&[
            ("all", "true"),
            ("settle-ms", "300"),
        ]))
        .unwrap();
        let fast_shots = fast_all.expand_shots(Path::new("/repo")).unwrap();
        assert!(fast_shots.iter().all(|shot| shot.settle_ms == 300));

        assert!(
            StudioScreenshotStep::from_invocation(&invocation(&[
                ("all", "true"),
                ("out", "single.png"),
            ]))
            .is_err()
        );
        assert!(ScreenshotRequest::from_invocation(&invocation(&[("out", "shot.bmp")])).is_err());
        assert!(ScreenshotRequest::from_invocation(&invocation(&[("preset", "nope")])).is_err());
        assert_eq!(
            ScreenshotRequest::from_invocation(&invocation(&[("pid", "4242")]))
                .unwrap()
                .pid,
            Some(4242)
        );
        assert!(ScreenshotRequest::from_invocation(&invocation(&[("pid", "0")])).is_err());
        assert!(ScreenshotRequest::from_invocation(&invocation(&[("pid", "2147483648")])).is_err());
    }

    #[test]
    fn builds_staged_layout_preserving_existing_tabs() {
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
            preset: ScreenshotPreset::LayoutPanes,
            urls: vec![
                "https://vmux.ai/".into(),
                "vmux://projects/".into(),
                "vmux://terminal/".into(),
            ],
        }
        .build(&original)
        .unwrap();
        let tabs = staged["tabs"].as_array().unwrap();
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0]["id"], "tab:1");
        assert_eq!(tabs[0]["is_active"], false);
        assert_eq!(tabs[1]["name"], STAGED_TAB_NAME);
        assert_eq!(tabs[1]["is_active"], true);
        assert_eq!(tabs[1]["root"]["direction"], "row");
        assert_eq!(
            tabs[1]["root"]["children"][0]["stacks"][0]["kind"],
            "browser"
        );
        assert_eq!(tabs[1]["root"]["children"][1]["direction"], "column");
        assert_eq!(
            tabs[1]["root"]["children"][1]["children"][0]["stacks"][0]["kind"],
            "browser"
        );
        assert_eq!(
            tabs[1]["root"]["children"][1]["children"][1]["stacks"][0]["kind"],
            "terminal"
        );

        for preset in ScreenshotPreset::PAGES {
            let urls: Vec<String> = preset
                .default_stage_urls()
                .iter()
                .map(|url| (*url).to_owned())
                .collect();
            let layout = StagedLayout { preset, urls }.build(&original).unwrap();
            let root = &layout["tabs"][1]["root"];
            assert_valid_staged_node(root);
        }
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
    fn clamps_capture_frame_and_lists_all_presets() {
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

        let catalog = ScreenshotPreset::format_catalog();
        for preset in ScreenshotPreset::ALL {
            assert!(catalog.contains(preset.name()));
            assert!(catalog.contains(preset.default_output()));
        }
        assert!(CaptureFrame::parse_line("FRAME 128 78 1144 744").is_ok());
        assert!(CaptureFrame::parse_line("FRAME 0 0 0 100").is_err());
    }
}
