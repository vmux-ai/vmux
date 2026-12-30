use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use crate::Result;
use crate::environment::Environment;
use crate::execution::{Execution, Failure};
use crate::fs_jobs::{CopyFile, CreateDirAll, OpenRead, RemoveDirAll, Rename};
use crate::product::ProductMetadata;
use crate::repository::Checkout;
use crate::temporary::Temporary;

pub(crate) mod cache;
pub(crate) mod cef;
pub(crate) mod cef_source;
pub(crate) mod conformance;
pub(crate) mod dependencies;
pub(crate) mod integration;
pub(crate) mod ios;
mod keychain;
pub(crate) mod release;
pub(crate) mod serve;
pub mod tailwind;

#[derive(Clone)]
pub struct Native {
    pub(crate) checkout: Checkout,
    environment: Arc<Mutex<Environment>>,
}

impl Native {
    pub fn new(checkout: &Checkout, environment: Environment) -> Self {
        Self {
            checkout: checkout.clone(),
            environment: Arc::new(Mutex::new(environment)),
        }
    }

    pub fn env_set(&self, name: &str, value: impl Into<OsString>) {
        self.environment
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .set(name, value);
    }

    pub(crate) fn env_remove(&self, name: &str) {
        self.environment
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(name);
    }

    pub fn env_command(&self, program: impl AsRef<OsStr>, dir: &Path) -> Command {
        self.environment
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .command(program, dir)
    }

    pub(crate) fn command(&self, program: impl AsRef<OsStr>) -> Command {
        self.env_command(program, &self.checkout.root)
    }

    pub fn get(&self, name: &str, default: impl AsRef<OsStr>) -> OsString {
        NativeEnvValue::from((self, name))
            .0
            .unwrap_or_else(|| default.as_ref().to_owned())
    }
}

impl From<&Native> for Environment {
    fn from(native: &Native) -> Self {
        native
            .environment
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl TryFrom<&Native> for ProductMetadata {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        Environment::from(native).product(&native.checkout.root)
    }
}

pub(crate) struct NativeEnvValue(pub(crate) Option<OsString>);

impl From<(&Native, &str)> for NativeEnvValue {
    fn from((native, name): (&Native, &str)) -> Self {
        Self(
            native
                .environment
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(name)
                .map(OsStr::to_os_string),
        )
    }
}

pub(crate) struct NativeEnvEq(pub(crate) bool);

impl From<(&Native, &str, &str)> for NativeEnvEq {
    fn from((native, name, expected): (&Native, &str, &str)) -> Self {
        Self(
            native
                .environment
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(name)
                == Some(OsStr::new(expected)),
        )
    }
}

pub(crate) struct NativeEnvPresent(pub(crate) bool);

impl From<(&Native, &str)> for NativeEnvPresent {
    fn from((native, name): (&Native, &str)) -> Self {
        Self(
            native
                .environment
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .present(name),
        )
    }
}

pub(crate) struct NativeEnvRequired(pub(crate) OsString);

impl TryFrom<(&Native, &str)> for NativeEnvRequired {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, name): (&Native, &str)) -> Result<Self> {
        Ok(Self(
            native
                .environment
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .required(name)?
                .to_os_string(),
        ))
    }
}

pub(crate) struct NativeIncremental(pub(crate) OsString);

impl From<(&Native, Option<&OsStr>)> for NativeIncremental {
    fn from((native, subcommand): (&Native, Option<&OsStr>)) -> Self {
        Self(
            native
                .environment
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .incremental(subcommand)
                .to_os_string(),
        )
    }
}

pub(crate) struct NativeHome(pub(crate) PathBuf);

impl TryFrom<&Native> for NativeHome {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        Ok(Self(PathBuf::from(
            NativeEnvRequired::try_from((native, "HOME"))?.0,
        )))
    }
}

pub(crate) struct NativeRun;

impl TryFrom<(&Native, &OsStr, &[&OsStr])> for NativeRun {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, program, args): (&Native, &OsStr, &[&OsStr])) -> Result<Self> {
        let mut command = native.command(program);
        command.args(args);
        Execution::new(command).run()?;
        Ok(Self)
    }
}

pub(crate) struct NativeOutput(pub(crate) Vec<u8>);

impl TryFrom<(&Native, &OsStr, &[&OsStr])> for NativeOutput {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, program, args): (&Native, &OsStr, &[&OsStr])) -> Result<Self> {
        let name = program.to_string_lossy().into_owned();
        let mut command = native.command(program);
        command.args(args);
        match Execution::new(command).output(None) {
            Ok(output) => Ok(Self(output.stdout)),
            Err(error) => Err(Failure::from_error(error).context(&name).into()),
        }
    }
}

pub(crate) struct NativeText(pub(crate) String);

impl TryFrom<(&Native, &OsStr, &[&OsStr])> for NativeText {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, program, args): (&Native, &OsStr, &[&OsStr])) -> Result<Self> {
        Ok(Self(String::from_utf8(
            NativeOutput::try_from((native, program, args))?.0,
        )?))
    }
}

pub(crate) struct NativePlist;

impl TryFrom<(&Native, &Path, &str)> for NativePlist {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, path, command): (&Native, &Path, &str)) -> Result<Self> {
        let buddy = native.get("PLIST_BUDDY", "/usr/libexec/PlistBuddy");
        NativeRun::try_from((
            native,
            buddy.as_os_str(),
            [OsStr::new("-c"), OsStr::new(command), path.as_os_str()].as_slice(),
        ))?;
        Ok(Self)
    }
}

pub(crate) struct NativeCopy;

impl TryFrom<(&Path, &Path)> for NativeCopy {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((source, destination): (&Path, &Path)) -> Result<Self> {
        if destination.exists() && source.canonicalize()? == destination.canonicalize()? {
            return Ok(Self);
        }
        if let Some(parent) = destination.parent() {
            CreateDirAll::try_from(parent.to_path_buf())?;
        }
        let parent = destination
            .parent()
            .ok_or("Copy destination has no parent")?;
        let temporary = Temporary::create(parent, ".vmux-copy")?;
        let staged = temporary.path().join("file");
        CopyFile::try_from((source.to_path_buf(), staged.clone()))?;
        Rename::try_from((staged, destination.to_path_buf()))?;
        Ok(Self)
    }
}

pub(crate) struct NativeChecksum(pub(crate) String);

impl TryFrom<&Path> for NativeChecksum {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(path: &Path) -> Result<Self> {
        let mut file = OpenRead::try_from(path.to_path_buf())?.0;
        let mut hash = Sha256::new();
        let mut buffer = [0; 65536];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
        }
        Ok(Self(format!("{:x}", hash.finalize())))
    }
}

pub(crate) struct NativeCargo(pub(crate) Native);

impl NativeCargo {
    pub(crate) fn tool(&self, program: &OsStr, args: &[OsString]) -> Result<()> {
        let key = match program.to_str() {
            Some("cargo") => Some("CARGO_BIN"),
            Some("dx") => Some("DX_BIN"),
            _ => None,
        };
        let program_path = key
            .and_then(|key| NativeEnvValue::from((&self.0, key)).0)
            .unwrap_or_else(|| program.to_os_string());
        let mut command = self.0.command(program_path);
        command.args(args);
        if program == "dx"
            && args
                .windows(2)
                .any(|pair| pair[0] == "--platform" && pair[1] == "web")
        {
            command.current_dir(self.0.checkout.root.join("website"));
        }
        Execution::new(command).run()
    }

    pub(crate) fn cargo(&self, args: &[OsString]) -> Result<()> {
        let original = NativeEnvValue::from((&self.0, "CARGO_INCREMENTAL")).0;
        let incremental =
            NativeIncremental::from((&self.0, args.first().map(OsString::as_os_str))).0;
        dependencies::CargoEnvironment::try_from(&self.0)?;
        self.0.env_set("CARGO_INCREMENTAL", incremental);
        let result = (|| -> Result<()> {
            self.tool(OsStr::new("cargo"), args)?;
            if matches!(
                args.first().and_then(|arg| arg.to_str()),
                Some("bench" | "build" | "check" | "clippy" | "doc" | "rustc" | "test")
            ) && !NativeEnvEq::from((&self.0, "CI", "true")).0
            {
                cache::RecordedSeed::try_from(&self.0)?;
            }
            Ok(())
        })();
        match original {
            Some(value) => self.0.env_set("CARGO_INCREMENTAL", value),
            None => self.0.env_remove("CARGO_INCREMENTAL"),
        }
        result
    }
}

pub(crate) struct NativeWeb(pub(crate) Native);

impl NativeWeb {
    pub(crate) fn css(&self) -> Result<()> {
        let binary = tailwind::NativeTailwind(self.0.clone())
            .configured()
            .unwrap_or_else(|| OsString::from("tailwindcss"));
        let mut command = self.0.command(binary);
        command
            .current_dir(self.0.checkout.root.join("website"))
            .args([
                "-i",
                "tailwind.input.css",
                "-o",
                "public/style.css",
                "--minify",
            ]);
        Execution::new(command).run()
    }

    pub(crate) fn flatten_web(&self) -> Result<()> {
        let public = self
            .0
            .checkout
            .target
            .join("dx/vmux_website/release/web/public");
        NativeCopy::try_from((
            public.join("_home/index.html").as_path(),
            public.join("index.html").as_path(),
        ))?;
        RemoveDirAll::try_from(public.join("_home"))?;
        Ok(())
    }

    pub(crate) fn run_demo_delegate(&self, args: &[OsString]) -> Result<()> {
        if !self
            .0
            .checkout
            .root
            .join("crates/sdk/vmux_dx/src/demo.rs")
            .is_file()
        {
            return Err(
                "vmux dx demo and vmux dx screenshot require the demo CLI feature (--features dx,demo)"
                    .into(),
            );
        }
        let mut environment = Environment::from(&self.0);
        for key in ["CARGO_BUILD_TARGET", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"] {
            environment.remove(key);
        }
        let target_dir =
            crate::repository::CheckoutToolsRoot::from((&self.0.checkout, &environment))
                .0
                .join(".vmux/demo");
        let program = environment
            .get("CARGO_BIN")
            .unwrap_or(OsStr::new("cargo"))
            .to_owned();
        let mut command = environment.command(program, &self.0.checkout.root);
        command
            .args([
                "run",
                "--locked",
                "--quiet",
                "-p",
                "vmux_cli",
                "--no-default-features",
                "--features",
                "dx,demo",
                "--target-dir",
            ])
            .arg(&target_dir)
            .arg("--")
            .args(args);
        Execution::new(command).run()
    }
}
