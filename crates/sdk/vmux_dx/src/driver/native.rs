use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use sha2::{Digest, Sha256};

use crate::Result;
use crate::environment::Environment;
use crate::execution::Execution;
use crate::product::ProductMetadata;
use crate::repository::Checkout;

mod bundle;
mod cache;
mod cef;
mod cef_source;
mod conformance;
mod dependencies;
mod integration;
mod ios;
mod keychain;
mod release;
mod serve;
mod tailwind;

pub struct Native {
    checkout: Checkout,
    environment: Mutex<Environment>,
}

impl Native {
    pub fn new(checkout: &Checkout, environment: Environment) -> Self {
        Self {
            checkout: checkout.clone(),
            environment: Mutex::new(environment),
        }
    }

    fn env_get(&self, name: &str) -> Option<OsString> {
        self.environment
            .lock()
            .unwrap()
            .get(name)
            .map(OsStr::to_os_string)
    }

    fn env_eq(&self, name: &str, expected: &str) -> bool {
        self.environment.lock().unwrap().get(name) == Some(OsStr::new(expected))
    }

    fn env_set(&self, name: &str, value: impl Into<OsString>) {
        self.environment.lock().unwrap().set(name, value);
    }

    fn env_remove(&self, name: &str) {
        self.environment.lock().unwrap().remove(name);
    }

    fn env_present(&self, name: &str) -> bool {
        self.environment.lock().unwrap().present(name)
    }

    fn env_required(&self, name: &str) -> Result<OsString> {
        Ok(self
            .environment
            .lock()
            .unwrap()
            .required(name)?
            .to_os_string())
    }

    fn env_command(&self, program: impl AsRef<OsStr>, dir: &Path) -> Command {
        self.environment.lock().unwrap().command(program, dir)
    }

    fn env_incremental(&self, subcommand: Option<&OsStr>) -> OsString {
        self.environment
            .lock()
            .unwrap()
            .incremental(subcommand)
            .to_os_string()
    }

    fn env_snapshot(&self) -> Environment {
        self.environment.lock().unwrap().clone()
    }

    fn product(&self) -> Result<ProductMetadata> {
        self.env_snapshot().product(&self.checkout.root)
    }

    fn command(&self, program: impl AsRef<OsStr>) -> Command {
        self.env_command(program, &self.checkout.root)
    }

    pub(crate) fn run_command(&self, program: impl AsRef<OsStr>, args: &[&OsStr]) -> Result<()> {
        let mut command = self.command(program);
        command.args(args);
        Execution::new(command).run()
    }

    pub(crate) fn output(&self, program: impl AsRef<OsStr>, args: &[&OsStr]) -> Result<Vec<u8>> {
        let name = program.as_ref().to_string_lossy().into_owned();
        let mut command = self.command(program);
        command.args(args);
        match Execution::new(command).output(None) {
            Ok(output) => Ok(output.stdout),
            Err(error) => Err(crate::execution::Failure::from_error(error)
                .context(&name)
                .into()),
        }
    }

    fn text(&self, program: impl AsRef<OsStr>, args: &[&OsStr]) -> Result<String> {
        Ok(String::from_utf8(self.output(program, args)?)?)
    }

    pub(crate) fn plist(&self, path: &Path, command: &str) -> Result<()> {
        self.run_command(
            self.get("PLIST_BUDDY", "/usr/libexec/PlistBuddy"),
            &[OsStr::new("-c"), OsStr::new(command), path.as_os_str()],
        )
    }

    fn get(&self, name: &str, default: impl AsRef<OsStr>) -> OsString {
        self.env_get(name)
            .unwrap_or_else(|| default.as_ref().to_owned())
    }

    fn home(&self) -> Result<PathBuf> {
        Ok(PathBuf::from(self.env_required("HOME")?))
    }

    fn copy(&self, source: &Path, destination: &Path) -> Result<()> {
        if destination.exists() && source.canonicalize()? == destination.canonicalize()? {
            return Ok(());
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        let parent = destination
            .parent()
            .ok_or("Copy destination has no parent")?;
        let temporary = crate::temporary::Temporary::create(parent, ".vmux-copy")?;
        let staged = temporary.path().join("file");
        fs::copy(source, &staged)?;
        fs::rename(staged, destination)?;
        Ok(())
    }

    fn checksum(&self, path: &Path) -> Result<String> {
        let mut file = fs::File::open(path)?;
        let mut hash = Sha256::new();
        let mut buffer = [0; 65536];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
        }
        Ok(format!("{:x}", hash.finalize()))
    }

    pub fn tool(&self, program: &OsStr, args: &[OsString]) -> Result<()> {
        let key = match program.to_str() {
            Some("cargo") => Some("CARGO_BIN"),
            Some("dx") => Some("DX_BIN"),
            _ => None,
        };
        let program_path = key
            .and_then(|key| self.env_get(key))
            .unwrap_or_else(|| program.to_os_string());
        let mut command = self.command(program_path);
        command.args(args);
        if program == "dx"
            && args
                .windows(2)
                .any(|pair| pair[0] == "--platform" && pair[1] == "web")
        {
            command.current_dir(self.checkout.root.join("website"));
        }
        Execution::new(command).run()
    }

    pub fn cargo(&self, args: &[OsString]) -> Result<()> {
        let original = self.env_get("CARGO_INCREMENTAL");
        let incremental = self.env_incremental(args.first().map(OsString::as_os_str));
        self.cargo_environment()?;
        self.env_set("CARGO_INCREMENTAL", incremental);
        let result = self.cargo_configured(args);
        match original {
            Some(value) => self.env_set("CARGO_INCREMENTAL", value),
            None => self.env_remove("CARGO_INCREMENTAL"),
        }
        result
    }

    fn cargo_configured(&self, args: &[OsString]) -> Result<()> {
        self.tool(OsStr::new("cargo"), args)?;
        if matches!(
            args.first().and_then(|arg| arg.to_str()),
            Some("bench" | "build" | "check" | "clippy" | "doc" | "rustc" | "test")
        ) && !self.env_eq("CI", "true")
        {
            self.record_seed()?;
        }
        Ok(())
    }

    pub fn css(&self) -> Result<()> {
        let binary = self
            .configured_tailwind()
            .unwrap_or_else(|| OsString::from("tailwindcss"));
        let mut command = self.command(binary);
        command
            .current_dir(self.checkout.root.join("website"))
            .args([
                "-i",
                "tailwind.input.css",
                "-o",
                "public/style.css",
                "--minify",
            ]);
        Execution::new(command).run()
    }

    pub fn flatten_web(&self) -> Result<()> {
        let public = self
            .checkout
            .target
            .join("dx/vmux_website/release/web/public");
        self.copy(&public.join("_home/index.html"), &public.join("index.html"))?;
        fs::remove_dir_all(public.join("_home"))?;
        Ok(())
    }

    #[cfg(not(feature = "demo"))]
    pub(crate) fn run_demo_delegate(&self, args: &[OsString]) -> Result<()> {
        if !self
            .checkout
            .root
            .join("crates/sdk/vmux_demo/Cargo.toml")
            .is_file()
        {
            return Err(
                "vmux dx demo and vmux dx screenshot require the demo CLI feature (--features dx,demo)"
                    .into(),
            );
        }
        let mut environment = self.env_snapshot();
        for key in ["CARGO_BUILD_TARGET", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"] {
            environment.remove(key);
        }
        let target_dir = crate::repository::CheckoutOps(&self.checkout)
            .tools_root(&environment)
            .join(".vmux/demo");
        let program = environment
            .get("CARGO_BIN")
            .unwrap_or(OsStr::new("cargo"))
            .to_owned();
        let mut command = environment.command(program, &self.checkout.root);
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
