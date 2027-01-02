use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::process::{self, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use vmux_path::{AtomicPublication, SecurePath, TempSequence};

use super::{CapturedScreenshot, DisplayUnlocked, OsWallpaperPath, StudioScreenshotSupported};
use crate::Result;
use crate::demo::screenshot::{BackdropKind, CaptureFrame, DEFAULT_SETTLE_MS, ScreenshotRequest};

const CAPTURE_SCRIPT: &str = include_str!("capture.swift");

struct ScratchDir(PathBuf);

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl TryFrom<()> for StudioScreenshotSupported {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        Ok(Self)
    }
}

impl TryFrom<&ScreenshotRequest> for CapturedScreenshot {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(request: &ScreenshotRequest) -> Result<Self> {
        if request.backdrop == BackdropKind::Custom
            && let Some(wallpaper) = &request.wallpaper
            && !wallpaper.is_file()
        {
            return Err(format!("Wallpaper file not found: {}", wallpaper.display()).into());
        }
        if let Some(parent) = request.output.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let seq = TempSequence::from(()).0;
        let temp_dir = env::temp_dir().join(format!(
            "vmux-dx-screenshot-{}-{nanos}-{seq}",
            process::id()
        ));
        fs::create_dir_all(&temp_dir)?;
        let temp = ScratchDir(temp_dir);
        let script_path = temp.0.join("capture.swift");
        AtomicPublication::from((
            script_path.as_ref(),
            CAPTURE_SCRIPT.as_bytes(),
            SecurePath::PRIVATE_FILE_MODE,
        ))
        .result?;
        let wallpaper_arg = request
            .wallpaper
            .as_ref()
            .map(|path| path.as_os_str().to_os_string())
            .unwrap_or_default();
        let backdrop_settle_ms = if request.stage_pages.is_empty() {
            request.settle_ms
        } else {
            DEFAULT_SETTLE_MS
        };
        let pid_arg = request.pid.map(|pid| pid.to_string()).unwrap_or_default();
        let output = Command::new("/usr/bin/swift")
            .arg(&script_path)
            .arg(&request.output)
            .arg(request.format.as_ref())
            .arg(request.backdrop.as_ref())
            .arg(request.theme.as_ref())
            .arg(request.padding.to_string())
            .arg(&request.app)
            .arg(backdrop_settle_ms.to_string())
            .arg(wallpaper_arg)
            .arg(pid_arg)
            .output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            if stderr.is_empty() {
                return Err(format!(
                    "Studio screenshot capture failed with exit status {}",
                    output.status
                )
                .into());
            }
            return Err(stderr.into());
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let frame_line = stdout
            .lines()
            .rev()
            .find(|line| line.starts_with("FRAME "))
            .ok_or("Studio screenshot helper did not report capture geometry")?;
        CaptureFrame::try_from(frame_line).map(Self)
    }
}

impl TryFrom<()> for DisplayUnlocked {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        if let Ok(output) = Command::new("ioreg")
            .args(["-n", "Root", "-d1", "-a"])
            .output()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some((_, after)) = text.split_once("<key>IOConsoleLocked</key>")
                && after.trim_start().starts_with("<true/>")
            {
                return Err(
                    "macOS screen is locked (IOConsoleLocked=true); unlock display before running vmux dx demo"
                        .into(),
                );
            }
        }
        Ok(Self)
    }
}

impl From<()> for OsWallpaperPath {
    fn from((): ()) -> Self {
        let aerial_script = concat!(
            "import plistlib, os\n",
            "p = os.path.expanduser('~/Library/Application Support/com.apple.wallpaper/Store/Index.plist')\n",
            "d = plistlib.load(open(p, 'rb'))\n",
            "ch = d['AllSpacesAndDisplays']['Linked']['Content']['Choices'][0]\n",
            "if ch.get('Provider') == 'com.apple.wallpaper.choice.aerials':\n",
            "    aid = plistlib.loads(ch['Configuration'])['assetID']\n",
            "    print(os.path.expanduser(f'~/Library/Application Support/com.apple.wallpaper/aerials/videos/{aid}.mov'))\n",
        );
        if let Ok(output) = Command::new("python3")
            .args(["-c", aerial_script])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            && output.status.success()
        {
            let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !raw.is_empty() {
                let candidate = PathBuf::from(raw);
                if fs::metadata(&candidate).is_ok_and(|meta| meta.is_file()) {
                    return Self(Some(candidate));
                }
            }
        }
        if let Ok(output) = Command::new("swift")
            .args([
                "-e",
                "import AppKit; if let s = NSScreen.main, let u = NSWorkspace.shared.desktopImageURL(for: s) { print(u.path) }",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            && output.status.success()
        {
            let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !raw.is_empty() {
                let candidate = PathBuf::from(raw);
                if fs::metadata(&candidate).is_ok_and(|meta| meta.is_file()) {
                    return Self(Some(candidate));
                }
            }
        }
        for fallback in [
            "/System/Library/CoreServices/DefaultDesktop.heic",
            "/System/Library/Desktop Pictures/Sonoma.heic",
            "/System/Library/Desktop Pictures/Mac Blue.heic",
            "/System/Library/Desktop Pictures/Radial Sky Blue.heic",
        ] {
            let candidate = PathBuf::from(fallback);
            if fs::metadata(&candidate).is_ok_and(|meta| meta.is_file()) {
                return Self(Some(candidate));
            }
        }
        Self(None)
    }
}
