use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::result;

use ron::extensions::Extensions;
use serde::{Deserialize, Deserializer};
use vmux_path::BoundedFile;

use crate::Result;

pub const DEFAULT_PADDING: u32 = 0;
pub const MAX_PADDING: u32 = 400;
pub const DEFAULT_SETTLE_MS: u64 = 300;
pub const DEFAULT_STAGED_SETTLE_MS: u64 = 1_200;
pub const MAX_SETTLE_MS: u64 = 10_000;
pub const DEFAULT_CONVERSATION_TIMEOUT_MS: u64 = 120_000;
pub const DEFAULT_APP: &str = "Vmux";
pub const DEFAULT_PROFILE: &str = "gregor";
pub const DEFAULT_PRESETS_PATH: &str = "website/screenshots.ron";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum BackdropTheme {
    #[default]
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
}

impl AsRef<str> for BackdropTheme {
    fn as_ref(&self) -> &str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

impl fmt::Display for BackdropTheme {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_ref())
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
}

impl AsRef<str> for BackdropKind {
    fn as_ref(&self) -> &str {
        match self {
            Self::Os => "os",
            Self::Gradient => "gradient",
            Self::Custom => "custom",
        }
    }
}

impl fmt::Display for BackdropKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_ref())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum StageArrangement {
    #[default]
    Row,
    PrimaryWithColumn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagePage {
    pub url: String,
    pub kind: String,
}

impl<'de> Deserialize<'de> for StagePage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct RawStagePage {
            url: String,
            #[serde(default)]
            kind: Option<String>,
        }
        let raw = RawStagePage::deserialize(deserializer)?;
        Ok(Self {
            url: raw.url,
            kind: raw.kind.unwrap_or_else(|| "browser".to_owned()),
        })
    }
}

impl TryFrom<&str> for StagePage {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("Page entry must not be empty".into());
        }
        if let Some((kind, url)) = trimmed.split_once('=')
            && !kind.is_empty()
            && kind
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_')
            && !url.trim().is_empty()
        {
            return Ok(Self {
                url: url.trim().to_owned(),
                kind: kind.to_ascii_lowercase(),
            });
        }
        Ok(Self {
            url: trimmed.to_owned(),
            kind: "browser".to_owned(),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum AgentChoice {
    #[default]
    Random,
    Named(String),
}

impl fmt::Display for AgentChoice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Random => formatter.write_str("random"),
            Self::Named(agent) => formatter.write_str(agent),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum CaptureTrigger {
    #[default]
    Complete,
    AwaitingApproval,
}

impl fmt::Display for CaptureTrigger {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Complete => formatter.write_str("complete"),
            Self::AwaitingApproval => formatter.write_str("awaiting-approval"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversationStage {
    pub agent: AgentChoice,
    pub prompt: String,
    pub capture_on: CaptureTrigger,
    pub timeout_ms: u64,
    pub cwd: Option<PathBuf>,
}

impl<'de> Deserialize<'de> for ConversationStage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct RawConversationStage {
            #[serde(default)]
            agent: AgentChoice,
            prompt: String,
            #[serde(default)]
            capture_on: CaptureTrigger,
            #[serde(default)]
            timeout_ms: Option<u64>,
            #[serde(default)]
            cwd: Option<PathBuf>,
        }
        let raw = RawConversationStage::deserialize(deserializer)?;
        Ok(Self {
            agent: raw.agent,
            prompt: raw.prompt,
            capture_on: raw.capture_on,
            timeout_ms: raw.timeout_ms.unwrap_or(DEFAULT_CONVERSATION_TIMEOUT_MS),
            cwd: raw.cwd,
        })
    }
}

impl ConversationStage {
    pub fn resolve_agent(
        &self,
        override_agent: Option<&str>,
        available: &[String],
        seed: u64,
        index: usize,
    ) -> Result<String> {
        if let Some(explicit) = override_agent
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            return Ok(explicit.to_owned());
        }
        match &self.agent {
            AgentChoice::Named(agent) if !agent.trim().is_empty() => Ok(agent.trim().to_owned()),
            AgentChoice::Named(_) => Err("Conversation preset agent name must not be empty".into()),
            AgentChoice::Random => {
                if available.is_empty() {
                    return Err("No ACP agents available for random selection".into());
                }
                let mixed = seed
                    .wrapping_add((index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
                    .wrapping_mul(0xBF58_476D_1CE4_E5B9);
                let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                let pick = ((mixed ^ (mixed >> 31)) as usize) % available.len();
                Ok(available[pick].clone())
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ScreenshotPreset {
    pub name: String,
    pub output: PathBuf,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub theme: BackdropTheme,
    #[serde(default)]
    pub pages: Vec<StagePage>,
    #[serde(default)]
    pub conversation: Option<ConversationStage>,
    #[serde(default)]
    pub assertions: Vec<String>,
    #[serde(default)]
    pub chapters: Vec<String>,
    #[serde(default)]
    pub batch: bool,
    #[serde(default)]
    pub layout: StageArrangement,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct ScreenshotCatalog {
    pub presets: Vec<ScreenshotPreset>,
}

impl TryFrom<&str> for ScreenshotCatalog {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(source: &str) -> Result<Self> {
        let catalog: Self = ron::Options::default()
            .with_default_extension(Extensions::IMPLICIT_SOME)
            .from_str(source)
            .map_err(|error| format!("Invalid screenshot preset catalog: {error}"))?;
        if catalog.presets.is_empty() {
            return Err("Screenshot preset catalog contains no presets".into());
        }
        Ok(catalog)
    }
}

impl ScreenshotCatalog {
    pub fn load(path: &Path) -> Result<Self> {
        let content =
            BoundedFile::read_regular_to_string(path, 4 * 1024 * 1024).map_err(|error| {
                format!(
                    "Failed to read screenshot preset catalog {}: {error}",
                    path.display()
                )
            })?;
        Self::try_from(content.as_str())
    }

    pub fn find(&self, name: &str) -> Result<&ScreenshotPreset> {
        let needle = name.trim().to_ascii_lowercase();
        self.presets
            .iter()
            .find(|preset| preset.name.to_ascii_lowercase() == needle)
            .ok_or_else(|| {
                format!("Unknown screenshot preset '{name}'; run --list-presets to see valid names")
                    .into()
            })
    }

    pub fn first(&self) -> Result<&ScreenshotPreset> {
        self.presets
            .first()
            .ok_or_else(|| "Screenshot preset catalog contains no presets".into())
    }

    pub fn batch_presets(&self) -> Vec<&ScreenshotPreset> {
        self.presets.iter().filter(|preset| preset.batch).collect()
    }

    pub fn format_catalog(&self) -> String {
        let mut output = String::new();
        for preset in &self.presets {
            let source_desc = if let Some(conversation) = &preset.conversation {
                format!(
                    "conversation={}/{}",
                    conversation.agent, conversation.capture_on
                )
            } else if preset.pages.is_empty() {
                "pages=[current-window]".to_owned()
            } else {
                let urls = preset
                    .pages
                    .iter()
                    .map(|page| page.url.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("pages=[{urls}]")
            };
            output.push_str(&format!(
                "{:<20} {:<52} backdrop=os theme={} {}\n",
                preset.name,
                preset.output.display(),
                preset.theme,
                source_desc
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
}

impl AsRef<str> for ImageFormat {
    fn as_ref(&self) -> &str {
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

impl TryFrom<(Self, Self, u32)> for CaptureFrame {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((window, display, padding): (Self, Self, u32)) -> Result<Self> {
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
}

impl TryFrom<&str> for CaptureFrame {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(line: &str) -> Result<Self> {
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
