use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::mem;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::Result;
use crate::environment::{EnvVar, Environment};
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

impl From<(&Path, &Path)> for FrontendPackageManager {
    fn from((frontend_dir, project_root): (&Path, &Path)) -> Self {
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
}

impl AsRef<str> for FrontendPackageManager {
    fn as_ref(&self) -> &str {
        match self {
            Self::Pnpm => "pnpm",
            Self::Bun => "bun",
            Self::Yarn => "yarn",
            Self::Npm => "npm",
        }
    }
}

impl From<FrontendPackageManager> for &'static str {
    fn from(pm: FrontendPackageManager) -> Self {
        match pm {
            FrontendPackageManager::Pnpm => "pnpm",
            FrontendPackageManager::Bun => "bun run",
            FrontendPackageManager::Yarn => "yarn",
            FrontendPackageManager::Npm => "npm run",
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

pub struct FrontendPlanner<'a> {
    pub root: &'a Path,
    pub config: &'a FrontendTargetConfig,
}

impl From<&FrontendPlanner<'_>> for Option<FrontendCodegenPlan> {
    fn from(planner: &FrontendPlanner<'_>) -> Self {
        let resolve = |raw: &str| {
            let candidate = PathBuf::from(raw);
            if candidate.is_absolute() {
                candidate
            } else {
                planner.root.join(candidate)
            }
        };
        let out_raw = planner
            .config
            .codegen_out
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())?;
        let src_raw = planner
            .config
            .codegen_src
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("src");
        Some(FrontendCodegenPlan {
            src: resolve(src_raw),
            out: resolve(out_raw),
        })
    }
}

impl TryFrom<(&FrontendPlanner<'_>, &Environment)> for FrontendServePlan {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((planner, env): (&FrontendPlanner<'_>, &Environment)) -> Result<Self> {
        let dir_raw = PathBuf::from(planner.config.dir.as_str());
        let dir = if dir_raw.is_absolute() {
            dir_raw
        } else {
            planner.root.join(dir_raw)
        };
        let pm = FrontendPackageManager::from((dir.as_path(), planner.root));
        let cmd_prefix: &'static str = pm.into();
        let dev_str = planner
            .config
            .dev
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{cmd_prefix} dev"));
        let dev_command = Vec::<OsString>::try_from(CommandSplitter(&dev_str))?;
        let url = planner
            .config
            .url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(DEFAULT_DEV_URL)
            .to_owned();
        let host_url = EnvVar::from((&env, "VMUX_HOST_URL"))
            .0
            .and_then(OsStr::to_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| DEFAULT_HOST_URL.to_owned());
        let bridge_token = EnvVar::from((&env, "VMUX_BRIDGE_TOKEN"))
            .0
            .and_then(OsStr::to_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| String::from(BridgeTokenSeed(planner.root)));
        Ok(Self {
            dir,
            dev_command,
            url,
            host_url,
            bridge_token,
            codegen: Option::<FrontendCodegenPlan>::from(planner),
        })
    }
}

impl TryFrom<&FrontendPlanner<'_>> for FrontendBuildPlan {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(planner: &FrontendPlanner<'_>) -> Result<Self> {
        let resolve = |raw: &str| {
            let candidate = PathBuf::from(raw);
            if candidate.is_absolute() {
                candidate
            } else {
                planner.root.join(candidate)
            }
        };
        let dir = resolve(planner.config.dir.as_str());
        let pm = FrontendPackageManager::from((dir.as_path(), planner.root));
        let cmd_prefix: &'static str = pm.into();
        let build_str = planner
            .config
            .build
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{cmd_prefix} build"));
        let build_command = Vec::<OsString>::try_from(CommandSplitter(&build_str))?;
        let dist = planner
            .config
            .dist
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(resolve)
            .unwrap_or_else(|| dir.join("dist"));
        Ok(Self {
            dir,
            build_command,
            dist,
            codegen: Option::<FrontendCodegenPlan>::from(planner),
        })
    }
}

struct BridgeTokenSeed<'a>(&'a Path);

impl From<BridgeTokenSeed<'_>> for String {
    fn from(seed: BridgeTokenSeed<'_>) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let mut hasher = Sha256::new();
        hasher.update(process::id().to_le_bytes());
        hasher.update(nanos.to_le_bytes());
        hasher.update(seq.to_le_bytes());
        hasher.update(seed.0.to_string_lossy().as_bytes());
        let digest = hasher.finalize();
        let mut token = Self::with_capacity(32);
        for byte in &digest[..16] {
            token.push_str(&format!("{byte:02x}"));
        }
        token
    }
}

pub(crate) struct CommandSplitter<'a>(pub(crate) &'a str);

impl TryFrom<CommandSplitter<'_>> for Vec<OsString> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(splitter: CommandSplitter<'_>) -> Result<Self> {
        let mut args = Self::new();
        let mut current = String::new();
        let mut quote: Option<char> = None;
        let mut chars = splitter.0.chars().peekable();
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
                        args.push(OsString::from(mem::take(&mut current)));
                    }
                }
                None => current.push(ch),
            }
        }
        if quote.is_some() {
            return Err(format!("Unterminated quote in frontend command '{}'", splitter.0).into());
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
