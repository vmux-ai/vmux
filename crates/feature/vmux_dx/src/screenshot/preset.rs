use std::fmt;
use std::path::{Path, PathBuf};

use crate::Result;

pub const DEFAULT_PADDING: u32 = 72;
pub const MAX_PADDING: u32 = 400;
pub const DEFAULT_SETTLE_MS: u64 = 300;
pub const DEFAULT_STAGED_SETTLE_MS: u64 = 1_200;
pub const MAX_SETTLE_MS: u64 = 10_000;
pub const DEFAULT_APP: &str = "Vmux";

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
pub enum BackdropKind {
    Os,
    Gradient,
    Custom,
}

impl BackdropKind {
    pub fn parse(raw: Option<&str>) -> Result<(Self, Option<PathBuf>)> {
        let Some(value) = raw else {
            return Ok((Self::Os, None));
        };
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err("Wallpaper value must not be empty".into());
        }
        match trimmed.to_ascii_lowercase().as_str() {
            "os" => Ok((Self::Os, None)),
            "gradient" => Ok((Self::Gradient, None)),
            _ => Ok((Self::Custom, Some(PathBuf::from(trimmed)))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Os => "os",
            Self::Gradient => "gradient",
            Self::Custom => "custom",
        }
    }
}

impl fmt::Display for BackdropKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenshotPreset {
    Hero,
    HeroPng,
    HeroLight,
    WorkspaceOverview,
    BrowserShared,
    AgentsApproval,
    CodeAndGit,
    ContainersVm,
    LayoutPanes,
    ProjectsSessions,
    RemoteIphone,
}

impl ScreenshotPreset {
    pub const ALL: [Self; 11] = [
        Self::Hero,
        Self::HeroPng,
        Self::HeroLight,
        Self::WorkspaceOverview,
        Self::BrowserShared,
        Self::AgentsApproval,
        Self::CodeAndGit,
        Self::ContainersVm,
        Self::LayoutPanes,
        Self::ProjectsSessions,
        Self::RemoteIphone,
    ];

    pub const PAGES: [Self; 8] = [
        Self::WorkspaceOverview,
        Self::BrowserShared,
        Self::AgentsApproval,
        Self::CodeAndGit,
        Self::ContainersVm,
        Self::LayoutPanes,
        Self::ProjectsSessions,
        Self::RemoteIphone,
    ];

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "hero" => Ok(Self::Hero),
            "hero-png" => Ok(Self::HeroPng),
            "hero-light" => Ok(Self::HeroLight),
            "workspace-overview" => Ok(Self::WorkspaceOverview),
            "browser-shared" => Ok(Self::BrowserShared),
            "agents-approval" => Ok(Self::AgentsApproval),
            "code-and-git" => Ok(Self::CodeAndGit),
            "containers-vm" => Ok(Self::ContainersVm),
            "layout-panes" => Ok(Self::LayoutPanes),
            "projects-sessions" => Ok(Self::ProjectsSessions),
            "remote-iphone" => Ok(Self::RemoteIphone),
            other => Err(format!(
                "Unknown screenshot preset '{other}'; run --list-presets to see valid names"
            )
            .into()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Hero => "hero",
            Self::HeroPng => "hero-png",
            Self::HeroLight => "hero-light",
            Self::WorkspaceOverview => "workspace-overview",
            Self::BrowserShared => "browser-shared",
            Self::AgentsApproval => "agents-approval",
            Self::CodeAndGit => "code-and-git",
            Self::ContainersVm => "containers-vm",
            Self::LayoutPanes => "layout-panes",
            Self::ProjectsSessions => "projects-sessions",
            Self::RemoteIphone => "remote-iphone",
        }
    }

    pub fn default_output(self) -> &'static str {
        match self {
            Self::Hero => "website/public/vmux-demo.jpg",
            Self::HeroPng => "website/public/vmux-demo.png",
            Self::HeroLight => "website/public/vmux-demo-light.png",
            Self::WorkspaceOverview => "website/public/screenshots/workspace-overview.png",
            Self::BrowserShared => "website/public/screenshots/browser-shared.png",
            Self::AgentsApproval => "website/public/screenshots/agents-approval.png",
            Self::CodeAndGit => "website/public/screenshots/code-and-git.png",
            Self::ContainersVm => "website/public/screenshots/containers-vm.png",
            Self::LayoutPanes => "website/public/screenshots/layout-panes.png",
            Self::ProjectsSessions => "website/public/screenshots/projects-sessions.png",
            Self::RemoteIphone => "website/public/screenshots/remote-iphone.png",
        }
    }

    pub fn default_theme(self) -> BackdropTheme {
        match self {
            Self::HeroLight => BackdropTheme::Light,
            _ => BackdropTheme::Dark,
        }
    }

    pub fn default_stage_urls(self) -> &'static [&'static str] {
        match self {
            Self::Hero | Self::HeroPng | Self::HeroLight => &[],
            Self::WorkspaceOverview => {
                &["https://vmux.ai/", "vmux://sessions/", "vmux://knowledge/"]
            }
            Self::BrowserShared => &["https://vmux.ai/", "vmux://sessions/"],
            Self::AgentsApproval => &["vmux://sessions/", "vmux://projects/"],
            Self::CodeAndGit => &["vmux://projects/", "vmux://terminal/"],
            Self::ContainersVm => &["vmux://vm/docker/containers"],
            Self::LayoutPanes => &["https://vmux.ai/", "vmux://projects/", "vmux://terminal/"],
            Self::ProjectsSessions => &["vmux://projects/", "vmux://sessions/"],
            Self::RemoteIphone => &["vmux://settings/"],
        }
    }

    pub fn format_catalog() -> String {
        let mut output = String::new();
        for preset in Self::ALL {
            let pages = preset.default_stage_urls();
            let pages_desc = if pages.is_empty() {
                "current-window".to_owned()
            } else {
                pages.join(", ")
            };
            output.push_str(&format!(
                "{:<20} {:<52} backdrop=os theme={} pages=[{}]\n",
                preset.name(),
                preset.default_output(),
                preset.default_theme(),
                pages_desc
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
