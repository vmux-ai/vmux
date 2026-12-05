use std::fmt;
use std::path::{Path, PathBuf};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

use crate::driver::screenshot::StudioScreenshotDriver;
use crate::host_steps::{NativeReady, NativeRunner};
use crate::repository::Checkout;
use crate::{ExecutionSet, Result, Step};

pub const DEFAULT_PADDING: u32 = 72;
pub const MAX_PADDING: u32 = 400;
pub const DEFAULT_SETTLE_MS: u64 = 300;
pub const MAX_SETTLE_MS: u64 = 10_000;
pub const DEFAULT_APP: &str = "Vmux";

pub(crate) struct ScreenshotPlugin;

impl bevy_app::Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, run_screenshot.in_set(ExecutionSet::RunNative));
    }
}

fn run_screenshot(steps: NativeReady<StudioScreenshotStep>, mut runner: NativeRunner) {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackdropTheme {
    Dark,
    Light,
}

impl BackdropTheme {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" => Ok(Self::Dark),
            "light" => Ok(Self::Light),
            other => Err(format!("Unsupported theme '{other}'; expected dark or light").into()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

impl fmt::Display for BackdropTheme {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenshotPreset {
    Hero,
    HeroPng,
    HeroLight,
}

impl ScreenshotPreset {
    pub const ALL: [Self; 3] = [Self::Hero, Self::HeroPng, Self::HeroLight];

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "hero" => Ok(Self::Hero),
            "hero-png" => Ok(Self::HeroPng),
            "hero-light" => Ok(Self::HeroLight),
            other => Err(format!(
                "Unknown screenshot preset '{other}'; expected hero, hero-png, or hero-light"
            )
            .into()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Hero => "hero",
            Self::HeroPng => "hero-png",
            Self::HeroLight => "hero-light",
        }
    }

    pub fn default_output(self) -> &'static str {
        match self {
            Self::Hero => "website/public/vmux-demo.jpg",
            Self::HeroPng => "website/public/vmux-demo.png",
            Self::HeroLight => "website/public/vmux-demo-light.png",
        }
    }

    pub fn default_theme(self) -> BackdropTheme {
        match self {
            Self::Hero | Self::HeroPng => BackdropTheme::Dark,
            Self::HeroLight => BackdropTheme::Light,
        }
    }

    pub fn format_catalog() -> String {
        let mut output = String::new();
        for preset in Self::ALL {
            output.push_str(&format!(
                "{:<12} {:<38} theme={}\n",
                preset.name(),
                preset.default_output(),
                preset.default_theme()
            ));
        }
        output
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
}

impl ImageFormat {
    pub fn from_path(path: &Path) -> Result<Self> {
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| value.to_ascii_lowercase());
        match extension.as_deref() {
            Some("png") => Ok(Self::Png),
            Some("jpg" | "jpeg") => Ok(Self::Jpeg),
            Some(other) => Err(format!(
                "Unsupported screenshot extension '.{other}'; use .png, .jpg, or .jpeg"
            )
            .into()),
            None => Err("Screenshot output path must end in .png, .jpg, or .jpeg".into()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureFrame {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl CaptureFrame {
    pub fn frame_window(window: Self, display: Self, padding: u32) -> Result<Self> {
        if window.width == 0 || window.height == 0 {
            return Err("Target window has zero area".into());
        }
        if display.width == 0 || display.height == 0 {
            return Err("Display has zero area".into());
        }
        let pad = i64::from(padding.min(MAX_PADDING));
        let win_left = i64::from(window.x);
        let win_top = i64::from(window.y);
        let win_right = win_left + i64::from(window.width);
        let win_bottom = win_top + i64::from(window.height);
        let disp_left = i64::from(display.x);
        let disp_top = i64::from(display.y);
        let disp_right = disp_left + i64::from(display.width);
        let disp_bottom = disp_top + i64::from(display.height);
        let left = (win_left - pad).max(disp_left).min(disp_right);
        let top = (win_top - pad).max(disp_top).min(disp_bottom);
        let right = (win_right + pad).min(disp_right).max(left);
        let bottom = (win_bottom + pad).min(disp_bottom).max(top);
        let width = u32::try_from(right - left).unwrap_or(0);
        let height = u32::try_from(bottom - top).unwrap_or(0);
        if width == 0 || height == 0 {
            return Err("Target window lies outside the selected display".into());
        }
        Ok(Self {
            x: i32::try_from(left).unwrap_or(display.x),
            y: i32::try_from(top).unwrap_or(display.y),
            width,
            height,
        })
    }

    pub fn parse_line(line: &str) -> Result<Self> {
        let mut parts = line.split_whitespace();
        if parts.next() != Some("FRAME") {
            return Err(format!("Unexpected capture metadata: {line}").into());
        }
        let x: i32 = parts
            .next()
            .ok_or("Missing capture frame x")?
            .parse()
            .map_err(|_| "Invalid capture frame x")?;
        let y: i32 = parts
            .next()
            .ok_or("Missing capture frame y")?
            .parse()
            .map_err(|_| "Invalid capture frame y")?;
        let width: u32 = parts
            .next()
            .ok_or("Missing capture frame width")?
            .parse()
            .map_err(|_| "Invalid capture frame width")?;
        let height: u32 = parts
            .next()
            .ok_or("Missing capture frame height")?
            .parse()
            .map_err(|_| "Invalid capture frame height")?;
        if width == 0 || height == 0 {
            return Err("Captured screenshot frame has zero area".into());
        }
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenshotRequest {
    pub preset: ScreenshotPreset,
    pub output: PathBuf,
    pub format: ImageFormat,
    pub theme: BackdropTheme,
    pub wallpaper: Option<PathBuf>,
    pub padding: u32,
    pub app: String,
    pub settle_ms: u64,
}

impl Default for ScreenshotRequest {
    fn default() -> Self {
        let preset = ScreenshotPreset::Hero;
        Self {
            preset,
            output: PathBuf::from(preset.default_output()),
            format: ImageFormat::Jpeg,
            theme: preset.default_theme(),
            wallpaper: None,
            padding: DEFAULT_PADDING,
            app: DEFAULT_APP.to_owned(),
            settle_ms: DEFAULT_SETTLE_MS,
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
        let wallpaper = match invocation.value("wallpaper") {
            Some(value) if !value.trim().is_empty() => Some(PathBuf::from(value)),
            Some(_) => return Err("Wallpaper path must not be empty".into()),
            None => None,
        };
        let padding = match invocation.value("padding") {
            Some(value) => value
                .trim()
                .parse::<u32>()
                .map_err(|_| {
                    format!("Invalid --padding value '{value}'; expected integer 0..={MAX_PADDING}")
                })?
                .min(MAX_PADDING),
            None => DEFAULT_PADDING,
        };
        let app = match invocation.value("app") {
            Some(value) if !value.trim().is_empty() => value.trim().to_owned(),
            Some(_) => return Err("App filter must not be empty".into()),
            None => DEFAULT_APP.to_owned(),
        };
        let settle_ms = match invocation.value("settle-ms") {
            Some(value) => value
                .trim()
                .parse::<u64>()
                .map_err(|_| {
                    format!("Invalid --settle-ms value '{value}'; expected non-negative integer")
                })?
                .min(MAX_SETTLE_MS),
            None => DEFAULT_SETTLE_MS,
        };
        Ok(Self {
            preset,
            output,
            format,
            theme,
            wallpaper,
            padding,
            app,
            settle_ms,
        })
    }

    pub fn resolve_paths(&self, root: &Path) -> Self {
        let output = if self.output.is_absolute() {
            self.output.clone()
        } else {
            root.join(&self.output)
        };
        let wallpaper = self.wallpaper.as_ref().map(|path| {
            if path.is_absolute() {
                path.clone()
            } else {
                root.join(path)
            }
        });
        Self {
            preset: self.preset,
            output,
            format: self.format,
            theme: self.theme,
            wallpaper,
            padding: self.padding,
            app: self.app.clone(),
            settle_ms: self.settle_ms,
        }
    }

    pub fn compute_frame(
        &self,
        window: CaptureFrame,
        display: CaptureFrame,
    ) -> Result<CaptureFrame> {
        CaptureFrame::frame_window(window, display, self.padding)
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(Step)]
pub(crate) struct StudioScreenshotStep {
    pub(crate) list_presets: bool,
    pub(crate) request: ScreenshotRequest,
}

impl StudioScreenshotStep {
    pub(crate) fn from_invocation(invocation: &CliInvocation) -> Result<Self> {
        if invocation.flag("list-presets") {
            return Ok(Self {
                list_presets: true,
                request: ScreenshotRequest::default(),
            });
        }
        Ok(Self {
            list_presets: false,
            request: ScreenshotRequest::from_invocation(invocation)?,
        })
    }

    pub(crate) fn run(&self, checkout: &Checkout) -> Result<()> {
        if self.list_presets {
            print!("{}", ScreenshotPreset::format_catalog());
            return Ok(());
        }
        let resolved = self.request.resolve_paths(&checkout.root);
        let frame = StudioScreenshotDriver::capture(&resolved)?;
        println!(
            "Captured {} ({}x{} pt, theme={})",
            resolved.output.display(),
            frame.width,
            frame.height,
            resolved.theme
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::OsString;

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
    fn resolves_default_and_named_presets() {
        let default_req = ScreenshotRequest::from_invocation(&invocation(&[])).unwrap();
        assert_eq!(default_req.preset, ScreenshotPreset::Hero);
        assert_eq!(
            default_req.output,
            PathBuf::from("website/public/vmux-demo.jpg")
        );
        assert_eq!(default_req.format, ImageFormat::Jpeg);
        assert_eq!(default_req.theme, BackdropTheme::Dark);
        assert_eq!(default_req.padding, DEFAULT_PADDING);
        assert_eq!(default_req.app, DEFAULT_APP);
        assert_eq!(default_req.settle_ms, DEFAULT_SETTLE_MS);

        let hero_png =
            ScreenshotRequest::from_invocation(&invocation(&[("preset", "hero-png")])).unwrap();
        assert_eq!(
            hero_png.output,
            PathBuf::from("website/public/vmux-demo.png")
        );
        assert_eq!(hero_png.format, ImageFormat::Png);
        assert_eq!(hero_png.theme, BackdropTheme::Dark);

        let hero_light =
            ScreenshotRequest::from_invocation(&invocation(&[("preset", "hero-light")])).unwrap();
        assert_eq!(
            hero_light.output,
            PathBuf::from("website/public/vmux-demo-light.png")
        );
        assert_eq!(hero_light.format, ImageFormat::Png);
        assert_eq!(hero_light.theme, BackdropTheme::Light);
    }

    #[test]
    fn parses_overrides_clamps_bounds_and_validates_inputs() {
        let req = ScreenshotRequest::from_invocation(&invocation(&[
            ("preset", "hero-light"),
            ("out", "custom/shot.JPEG"),
            ("theme", "dark"),
            ("wallpaper", "assets/bg.png"),
            ("padding", "999"),
            ("app", "vmux_desktop"),
            ("settle-ms", "450"),
        ]))
        .unwrap();
        assert_eq!(req.output, PathBuf::from("custom/shot.JPEG"));
        assert_eq!(req.format, ImageFormat::Jpeg);
        assert_eq!(req.theme, BackdropTheme::Dark);
        assert_eq!(req.wallpaper, Some(PathBuf::from("assets/bg.png")));
        assert_eq!(req.padding, MAX_PADDING);
        assert_eq!(req.app, "vmux_desktop");
        assert_eq!(req.settle_ms, 450);

        let resolved = req.resolve_paths(Path::new("/repo"));
        assert_eq!(resolved.output, PathBuf::from("/repo/custom/shot.JPEG"));
        assert_eq!(
            resolved.wallpaper,
            Some(PathBuf::from("/repo/assets/bg.png"))
        );

        let abs = ScreenshotRequest::from_invocation(&invocation(&[
            ("out", "/tmp/shot.png"),
            ("wallpaper", "/tmp/wall.jpg"),
        ]))
        .unwrap()
        .resolve_paths(Path::new("/repo"));
        assert_eq!(abs.output, PathBuf::from("/tmp/shot.png"));
        assert_eq!(abs.wallpaper, Some(PathBuf::from("/tmp/wall.jpg")));

        assert!(ScreenshotRequest::from_invocation(&invocation(&[("out", "shot.bmp")])).is_err());
        assert!(ScreenshotRequest::from_invocation(&invocation(&[("padding", "-5")])).is_err());
        assert!(ScreenshotRequest::from_invocation(&invocation(&[("settle-ms", "abc")])).is_err());
        assert!(ScreenshotRequest::from_invocation(&invocation(&[("theme", "neon")])).is_err());
        assert!(ScreenshotRequest::from_invocation(&invocation(&[("preset", "nope")])).is_err());
    }

    #[test]
    fn clamps_capture_frame_to_containing_display() {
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
        let request = ScreenshotRequest::default();
        assert_eq!(
            request.compute_frame(centered, display).unwrap(),
            CaptureFrame {
                x: 128,
                y: 78,
                width: 1144,
                height: 744,
            }
        );

        let near_edge = CaptureFrame {
            x: 10,
            y: 20,
            width: 1420,
            height: 870,
        };
        assert_eq!(
            CaptureFrame::frame_window(near_edge, display, 72).unwrap(),
            display
        );

        let secondary_display = CaptureFrame {
            x: 1440,
            y: -180,
            width: 1920,
            height: 1080,
        };
        let secondary_window = CaptureFrame {
            x: 1460,
            y: -160,
            width: 1200,
            height: 800,
        };
        assert_eq!(
            CaptureFrame::frame_window(secondary_window, secondary_display, 72).unwrap(),
            CaptureFrame {
                x: 1440,
                y: -180,
                width: 1292,
                height: 892,
            }
        );

        let zero_window = CaptureFrame {
            x: 100,
            y: 100,
            width: 0,
            height: 600,
        };
        assert!(CaptureFrame::frame_window(zero_window, display, 72).is_err());
    }

    #[test]
    fn lists_presets_and_parses_frame_metadata() {
        let catalog = ScreenshotPreset::format_catalog();
        assert!(catalog.contains("hero"));
        assert!(catalog.contains("website/public/vmux-demo.jpg"));
        assert!(catalog.contains("hero-png"));
        assert!(catalog.contains("website/public/vmux-demo.png"));
        assert!(catalog.contains("hero-light"));
        assert!(catalog.contains("website/public/vmux-demo-light.png"));

        let step = StudioScreenshotStep::from_invocation(&invocation(&[("list-presets", "true")]))
            .unwrap();
        assert!(step.list_presets);

        assert_eq!(
            CaptureFrame::parse_line("FRAME 128 78 1144 744").unwrap(),
            CaptureFrame {
                x: 128,
                y: 78,
                width: 1144,
                height: 744,
            }
        );
        assert!(CaptureFrame::parse_line("FRAME 0 0 0 100").is_err());
    }
}
