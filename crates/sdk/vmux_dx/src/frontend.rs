use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::Result;
use crate::environment::Environment;
use crate::fs_jobs::ReadSymlinkMetadata;
use crate::project_config::FrontendTargetConfig;

#[cfg(test)]
mod tests;

const DEFAULT_DEV_URL: &str = "http://127.0.0.1:5173";
const DEFAULT_HOST_URL: &str = "http://127.0.0.1:3030";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontendPackageManager {
    Pnpm,
    Bun,
    Yarn,
    Npm,
}

impl FrontendPackageManager {
    pub fn detect(frontend_dir: &Path, project_root: &Path) -> Self {
        for base in [frontend_dir, project_root] {
            if ReadSymlinkMetadata::try_from(base.join("pnpm-lock.yaml")).is_ok() {
                return Self::Pnpm;
            }
            if ReadSymlinkMetadata::try_from(base.join("bun.lock")).is_ok()
                || ReadSymlinkMetadata::try_from(base.join("bun.lockb")).is_ok()
            {
                return Self::Bun;
            }
            if ReadSymlinkMetadata::try_from(base.join("yarn.lock")).is_ok() {
                return Self::Yarn;
            }
            if ReadSymlinkMetadata::try_from(base.join("package-lock.json")).is_ok() {
                return Self::Npm;
            }
        }
        Self::Npm
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pnpm => "pnpm",
            Self::Bun => "bun",
            Self::Yarn => "yarn",
            Self::Npm => "npm",
        }
    }

    pub fn script_command(self, script: &str) -> String {
        match self {
            Self::Pnpm => format!("pnpm {script}"),
            Self::Bun => format!("bun run {script}"),
            Self::Yarn => format!("yarn {script}"),
            Self::Npm => format!("npm run {script}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontendCodegenPlan {
    pub src: PathBuf,
    pub out: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontendServePlan {
    pub dir: PathBuf,
    pub dev_command: Vec<OsString>,
    pub url: String,
    pub host_url: String,
    pub bridge_token: String,
    pub codegen: Option<FrontendCodegenPlan>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontendBuildPlan {
    pub dir: PathBuf,
    pub build_command: Vec<OsString>,
    pub dist: PathBuf,
    pub codegen: Option<FrontendCodegenPlan>,
}

pub(crate) struct FrontendPlanner<'a> {
    pub(crate) root: &'a Path,
    pub(crate) config: &'a FrontendTargetConfig,
}

impl FrontendPlanner<'_> {
    pub(crate) fn serve_plan(&self, env: &Environment) -> Result<FrontendServePlan> {
        let dir = self.resolve_path(&self.config.dir);
        let pm = FrontendPackageManager::detect(&dir, self.root);
        let dev_str = self
            .config
            .dev
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| pm.script_command("dev"));
        let dev_command = CommandSplitter(&dev_str).split()?;
        let url = self
            .config
            .url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(DEFAULT_DEV_URL)
            .to_owned();
        let host_url = env
            .get("VMUX_HOST_URL")
            .and_then(OsStr::to_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| DEFAULT_HOST_URL.to_owned());
        let bridge_token = env
            .get("VMUX_BRIDGE_TOKEN")
            .and_then(OsStr::to_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| BridgeTokenSeed(self.root).generate());
        Ok(FrontendServePlan {
            dir,
            dev_command,
            url,
            host_url,
            bridge_token,
            codegen: self.codegen_plan(),
        })
    }

    pub(crate) fn build_plan(&self) -> Result<FrontendBuildPlan> {
        let dir = self.resolve_path(&self.config.dir);
        let pm = FrontendPackageManager::detect(&dir, self.root);
        let build_str = self
            .config
            .build
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| pm.script_command("build"));
        let build_command = CommandSplitter(&build_str).split()?;
        let dist = self
            .config
            .dist
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| self.resolve_path(value))
            .unwrap_or_else(|| dir.join("dist"));
        Ok(FrontendBuildPlan {
            dir,
            build_command,
            dist,
            codegen: self.codegen_plan(),
        })
    }

    fn codegen_plan(&self) -> Option<FrontendCodegenPlan> {
        let out_raw = self
            .config
            .codegen_out
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())?;
        let src_raw = self
            .config
            .codegen_src
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("src");
        Some(FrontendCodegenPlan {
            src: self.resolve_path(src_raw),
            out: self.resolve_path(out_raw),
        })
    }

    fn resolve_path(&self, raw: &str) -> PathBuf {
        let candidate = PathBuf::from(raw);
        if candidate.is_absolute() {
            candidate
        } else {
            self.root.join(candidate)
        }
    }
}

struct BridgeTokenSeed<'a>(&'a Path);

impl BridgeTokenSeed<'_> {
    fn generate(&self) -> String {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let mut hasher = Sha256::new();
        hasher.update(std::process::id().to_le_bytes());
        hasher.update(nanos.to_le_bytes());
        hasher.update(seq.to_le_bytes());
        hasher.update(self.0.to_string_lossy().as_bytes());
        let digest = hasher.finalize();
        let mut token = String::with_capacity(32);
        for byte in &digest[..16] {
            token.push_str(&format!("{byte:02x}"));
        }
        token
    }
}

pub(crate) struct CommandSplitter<'a>(pub(crate) &'a str);

impl CommandSplitter<'_> {
    pub(crate) fn split(&self) -> Result<Vec<OsString>> {
        let mut args = Vec::new();
        let mut current = String::new();
        let mut quote: Option<char> = None;
        let mut chars = self.0.chars().peekable();
        while let Some(ch) = chars.next() {
            match quote {
                Some(active) if ch == active => {
                    quote = None;
                }
                Some(_) => current.push(ch),
                None if ch == '\'' || ch == '"' => {
                    quote = Some(ch);
                }
                None if ch == '\\' => {
                    if let Some(escaped) = chars.next() {
                        current.push(escaped);
                    }
                }
                None if ch.is_whitespace() => {
                    if !current.is_empty() {
                        args.push(OsString::from(std::mem::take(&mut current)));
                    }
                }
                None => current.push(ch),
            }
        }
        if quote.is_some() {
            return Err(format!("Unterminated quote in frontend command '{}'", self.0).into());
        }
        if !current.is_empty() {
            args.push(OsString::from(current));
        }
        if args.is_empty() {
            return Err("Frontend command must not be empty".into());
        }
        Ok(args)
    }
}
