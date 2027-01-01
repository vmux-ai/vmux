use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use crate::Result;
use crate::environment::{
    CargoIncremental, CommandSpec, EnvPresent, EnvVar, Environment, RequiredEnvVar,
};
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
    pub(crate) environment: Arc<Mutex<Environment>>,
}

impl From<(&Checkout, Environment)> for Native {
    fn from((checkout, environment): (&Checkout, Environment)) -> Self {
        Self {
            checkout: checkout.clone(),
            environment: Arc::new(Mutex::new(environment)),
        }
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
        ProductMetadata::try_from((&Environment::from(native), &native.checkout.root))
    }
}

pub(crate) struct NativeEnvValue(pub(crate) Option<OsString>);

impl From<(&Native, &str)> for NativeEnvValue {
    fn from((native, name): (&Native, &str)) -> Self {
        Self(
            EnvVar::from((
                &*(native
                    .environment
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())),
                name,
            ))
            .0
            .map(OsStr::to_os_string),
        )
    }
}

pub(crate) struct NativeEnvEq(pub(crate) bool);

impl From<(&Native, &str, &str)> for NativeEnvEq {
    fn from((native, name, expected): (&Native, &str, &str)) -> Self {
        Self(
            EnvVar::from((
                &*(native
                    .environment
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())),
                name,
            ))
            .0 == Some(OsStr::new(expected)),
        )
    }
}

pub(crate) struct NativeEnvPresent(pub(crate) bool);

impl From<(&Native, &str)> for NativeEnvPresent {
    fn from((native, name): (&Native, &str)) -> Self {
        Self(
            EnvPresent::from((
                &*(native
                    .environment
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())),
                name,
            ))
            .0,
        )
    }
}

pub(crate) struct NativeEnvRequired(pub(crate) OsString);

impl TryFrom<(&Native, &str)> for NativeEnvRequired {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, name): (&Native, &str)) -> Result<Self> {
        Ok(Self(
            RequiredEnvVar::try_from((
                &*(native
                    .environment
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())),
                name,
            ))
            .map(|v| v.0)?
            .to_os_string(),
        ))
    }
}

pub(crate) struct NativeIncremental(pub(crate) OsString);

impl From<(&Native, Option<&OsStr>)> for NativeIncremental {
    fn from((native, subcommand): (&Native, Option<&OsStr>)) -> Self {
        Self(
            CargoIncremental::from((
                &*(native
                    .environment
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())),
                subcommand,
            ))
            .0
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
        let mut command = Command::from(CommandSpec(
            &Environment::from(native),
            program,
            &native.checkout.root,
        ));
        command.args(args);
        <()>::try_from(Execution::from(command))?;
        Ok(Self)
    }
}

pub(crate) struct NativeOutput(pub(crate) Vec<u8>);

impl TryFrom<(&Native, &OsStr, &[&OsStr])> for NativeOutput {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, program, args): (&Native, &OsStr, &[&OsStr])) -> Result<Self> {
        let name = program.to_string_lossy().into_owned();
        let mut command = Command::from(CommandSpec(
            &Environment::from(native),
            program,
            &native.checkout.root,
        ));
        command.args(args);
        match Output::try_from(Execution::from(command)) {
            Ok(output) => Ok(Self(output.stdout)),
            Err(error) => Err(Failure::from((Failure::from(error), name.as_str())).into()),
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
        let buddy = NativeEnvValue::from((native, "PLIST_BUDDY"))
            .0
            .unwrap_or_else(|| OsString::from("/usr/libexec/PlistBuddy"));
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
        let temporary = Temporary::try_from((parent, ".vmux-copy"))?;
        let staged = temporary.path.join("file");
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

pub(crate) enum NativeCargo<'a> {
    Tool(Native, &'a OsStr, &'a [OsString]),
    Cargo(Native, &'a [OsString]),
}

impl TryFrom<NativeCargo<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(request: NativeCargo<'_>) -> Result<Self> {
        match request {
            NativeCargo::Tool(native, program, args) => {
                let key = match program.to_str() {
                    Some("cargo") => Some("CARGO_BIN"),
                    Some("dx") => Some("DX_BIN"),
                    _ => None,
                };
                let program_path = key
                    .and_then(|key| NativeEnvValue::from((&native, key)).0)
                    .unwrap_or_else(|| program.to_os_string());
                let mut command = Command::from(CommandSpec(
                    &Environment::from(&native),
                    program_path,
                    &native.checkout.root,
                ));
                command.args(args);
                if program == "dx"
                    && args
                        .windows(2)
                        .any(|pair| pair[0] == "--platform" && pair[1] == "web")
                {
                    command.current_dir(native.checkout.root.join("website"));
                }
                <()>::try_from(Execution::from(command))
            }
            NativeCargo::Cargo(native, args) => {
                let original = NativeEnvValue::from((&native, "CARGO_INCREMENTAL")).0;
                let incremental =
                    NativeIncremental::from((&native, args.first().map(OsString::as_os_str))).0;
                dependencies::CargoEnvironment::try_from(&native)?;
                native
                    .environment
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .values
                    .insert(("CARGO_INCREMENTAL").into(), incremental);
                let result = (|| -> Result<()> {
                    Self::try_from(NativeCargo::Tool(native.clone(), OsStr::new("cargo"), args))?;
                    if matches!(
                        args.first().and_then(|arg| arg.to_str()),
                        Some("bench" | "build" | "check" | "clippy" | "doc" | "rustc" | "test")
                    ) && !NativeEnvEq::from((&native, "CI", "true")).0
                    {
                        cache::RecordedSeed::try_from(&native)?;
                    }
                    Ok(())
                })();
                {
                    let mut env = native
                        .environment
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    match original {
                        Some(value) => {
                            env.values.insert("CARGO_INCREMENTAL".into(), value);
                        }
                        None => {
                            env.values.remove(OsStr::new("CARGO_INCREMENTAL"));
                        }
                    }
                }
                result
            }
        }
    }
}

pub(crate) enum NativeWeb<'a> {
    Css(Native),
    Flatten(Native),
    DemoDelegate(Native, &'a [OsString]),
}

impl TryFrom<NativeWeb<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(request: NativeWeb<'_>) -> Result<Self> {
        match request {
            NativeWeb::Css(native) => {
                let binary = Option::<OsString>::from(&tailwind::NativeTailwind(native.clone()))
                    .unwrap_or_else(|| OsString::from("tailwindcss"));
                let mut command = Command::from(CommandSpec(
                    &Environment::from(&native),
                    binary,
                    &native.checkout.root,
                ));
                command
                    .current_dir(native.checkout.root.join("website"))
                    .args([
                        "-i",
                        "tailwind.input.css",
                        "-o",
                        "public/style.css",
                        "--minify",
                    ]);
                <()>::try_from(Execution::from(command))
            }
            NativeWeb::Flatten(native) => {
                let public = native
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
            NativeWeb::DemoDelegate(native, args) => {
                if !native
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
                let mut environment = Environment::from(&native);
                for key in ["CARGO_BUILD_TARGET", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"] {
                    environment.values.remove(OsStr::new(key));
                }
                let target_dir =
                    crate::repository::CheckoutToolsRoot::from((&native.checkout, &environment))
                        .0
                        .join(".vmux/demo");
                let program = EnvVar::from((&environment, "CARGO_BIN"))
                    .0
                    .unwrap_or(OsStr::new("cargo"))
                    .to_owned();
                let mut command =
                    Command::from(CommandSpec(&environment, program, &native.checkout.root));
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
                <()>::try_from(Execution::from(command))
            }
        }
    }
}
