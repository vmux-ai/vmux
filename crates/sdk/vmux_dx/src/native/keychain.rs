use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::{env, fs};

use vmux_path::{AtomicPublication, SecurePath};

use crate::Result;
use crate::environment::{CommandSpec, Environment, RequiredEnvVar};
use crate::execution::Execution;
use crate::temporary::Temporary;

pub(super) struct Keychain {
    original: Vec<OsString>,
    path: Option<PathBuf>,
    temporary: Option<Temporary>,
    root: PathBuf,
    environment: Environment,
}

impl TryFrom<(&Path, &Environment)> for Keychain {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, environment): (&Path, &Environment)) -> Result<Self> {
        let mut command = Command::from(CommandSpec(&environment, "security", root));
        command.args(["list-keychains", "-d", "user"]);
        let output = String::from_utf8(Output::try_from(Execution::from(command))?.stdout)?;
        let mut original = Vec::new();
        for line in output.lines() {
            let path = line.trim().trim_matches('"');
            if !path.is_empty() {
                original.push(path.into());
            }
        }
        Ok(Self {
            original,
            path: None,
            temporary: None,
            root: root.to_path_buf(),
            environment: environment.clone(),
        })
    }
}

pub(super) struct KeychainSetup(pub(super) PathBuf);

impl TryFrom<(&Path, &Environment, &mut Keychain)> for KeychainSetup {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (root, environment, keychain): (&Path, &Environment, &mut Keychain),
    ) -> Result<Self> {
        let certificate = RequiredEnvVar::try_from((&environment, "APPLE_CERTIFICATE"))
            .map(|v| v.0)?
            .to_os_string();
        let import_password =
            RequiredEnvVar::try_from((&environment, "APPLE_CERTIFICATE_PASSWORD"))
                .map(|v| v.0)?
                .to_os_string();
        let identity = RequiredEnvVar::try_from((&environment, "APPLE_SIGNING_IDENTITY"))
            .map(|v| v.0)?
            .to_os_string();
        keychain.temporary = Some(Temporary::try_from((&env::temp_dir(), "vmux-build"))?);
        let directory = &keychain
            .temporary
            .as_ref()
            .ok_or("Missing signing directory")?
            .path;
        let path = directory.join("signing.keychain-db");
        let certificate_path = directory.join("cert.p12");
        keychain.path = Some(path.clone());
        let mut decode_command = Command::from(CommandSpec(&environment, "base64", root));
        decode_command.arg("--decode");
        let certificate = Output::try_from(Execution::from((
            decode_command,
            certificate.as_encoded_bytes(),
        )))?
        .stdout;
        AtomicPublication::from((
            certificate_path.as_ref(),
            certificate.as_ref(),
            SecurePath::PRIVATE_FILE_MODE,
        ))
        .result?;
        let _cert_cleanup = TempCertificate(certificate_path.clone());
        let command = Command::from(CommandSpec(&environment, "uuidgen", root));
        let password = String::from_utf8(Output::try_from(Execution::from(command))?.stdout)?;
        let password = password.trim();
        for args in [
            vec![
                OsString::from("create-keychain"),
                "-p".into(),
                password.into(),
                path.as_os_str().to_owned(),
            ],
            vec![
                "set-keychain-settings".into(),
                "-lut".into(),
                "21600".into(),
                path.as_os_str().to_owned(),
            ],
            vec![
                "unlock-keychain".into(),
                "-p".into(),
                password.into(),
                path.as_os_str().to_owned(),
            ],
            vec![
                "import".into(),
                certificate_path.into_os_string(),
                "-P".into(),
                import_password,
                "-A".into(),
                "-f".into(),
                "pkcs12".into(),
                "-k".into(),
                path.as_os_str().to_owned(),
            ],
            vec![
                "set-key-partition-list".into(),
                "-S".into(),
                "apple-tool:,apple:".into(),
                "-k".into(),
                password.into(),
                path.as_os_str().to_owned(),
            ],
        ] {
            let mut command = Command::from(CommandSpec(&environment, "security", root));
            command.args(args);
            <()>::try_from(Execution::from(command))?;
        }
        drop(_cert_cleanup);
        let mut activate = Command::from(CommandSpec(&environment, "security", root));
        activate
            .args(["list-keychains", "-d", "user", "-s"])
            .arg(&path)
            .args(&keychain.original);
        <()>::try_from(Execution::from(activate))?;
        let mut find = Command::from(CommandSpec(&environment, "security", root));
        find.args(["find-identity", "-v", "-p", "codesigning"])
            .arg(&path);
        let output = String::from_utf8(Output::try_from(Execution::from(find))?.stdout)?;
        if !output.contains(&format!("\"{}\"", identity.to_string_lossy())) {
            return Err("APPLE_SIGNING_IDENTITY does not match the imported identity".into());
        }
        Ok(Self(path))
    }
}

struct TempCertificate(PathBuf);

impl Drop for TempCertificate {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Drop for Keychain {
    fn drop(&mut self) {
        if !self.original.is_empty() || self.path.is_some() {
            let _ = Command::from(CommandSpec(&self.environment, "security", &self.root))
                .args(["list-keychains", "-d", "user", "-s"])
                .args(&self.original)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        if let Some(path) = &self.path {
            let _ = Command::from(CommandSpec(&self.environment, "security", &self.root))
                .arg("delete-keychain")
                .arg(path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}
