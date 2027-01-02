use std::collections::BTreeMap;
use std::env;
#[cfg(feature = "development")]
use std::error::Error as StdError;
use std::ffi::{OsStr, OsString};
#[cfg(feature = "development")]
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use vmux_job::process::GIT_ISOLATED_ENV_VARS;

#[cfg(feature = "development")]
use crate::Result;
#[cfg(feature = "development")]
use crate::product::ProductMetadata;

#[derive(Clone)]
pub struct Environment {
    pub values: BTreeMap<OsString, OsString>,
}

impl Default for Environment {
    fn default() -> Self {
        let mut values: BTreeMap<OsString, OsString> = env::vars_os().collect();
        for name in GIT_ISOLATED_ENV_VARS {
            values.remove(OsStr::new(name));
        }
        Self { values }
    }
}

impl AsRef<Self> for Environment {
    fn as_ref(&self) -> &Self {
        self
    }
}

#[derive(bevy_ecs::prelude::Resource, Clone, Default)]
pub struct ProcessEnvironment(pub Environment);

#[derive(Clone, Copy)]
pub struct EnvVar<'a>(pub Option<&'a OsStr>);

impl<'a, E: AsRef<Environment> + ?Sized> From<(&'a E, &str)> for EnvVar<'a> {
    fn from((environment, name): (&'a E, &str)) -> Self {
        Self(
            environment
                .as_ref()
                .values
                .get(OsStr::new(name))
                .map(OsString::as_os_str),
        )
    }
}

#[derive(Clone, Copy)]
pub struct EnvPresent(pub bool);

impl<E: AsRef<Environment> + ?Sized> From<(&E, &str)> for EnvPresent {
    fn from((environment, name): (&E, &str)) -> Self {
        Self(
            EnvVar::from((environment.as_ref(), name))
                .0
                .is_some_and(|value| !value.is_empty()),
        )
    }
}

#[cfg(feature = "development")]
#[derive(Clone, Copy)]
pub struct RequiredEnvVar<'a>(pub &'a OsStr);

#[cfg(feature = "development")]
impl<'a, E: AsRef<Environment> + ?Sized> TryFrom<(&'a E, &str)> for RequiredEnvVar<'a> {
    type Error = Box<dyn StdError + Send + Sync>;

    fn try_from((environment, name): (&'a E, &str)) -> Result<Self> {
        match EnvVar::from((environment.as_ref(), name)).0 {
            Some(value) if !value.is_empty() => Ok(Self(value)),
            _ => Err(format!("Missing {name}").into()),
        }
    }
}

#[cfg(any(feature = "development", test))]
#[derive(Clone, Copy)]
pub struct CargoIncremental<'a>(pub &'a OsStr);

#[cfg(any(feature = "development", test))]
impl<'a, E: AsRef<Environment> + ?Sized> From<(&'a E, Option<&'a OsStr>)> for CargoIncremental<'a> {
    fn from((environment, command): (&'a E, Option<&'a OsStr>)) -> Self {
        let environment = environment.as_ref();
        if let Some(value) = EnvVar::from((environment, "CARGO_INCREMENTAL")).0
            && !value.is_empty()
        {
            return Self(value);
        }
        if EnvVar::from((environment, "CI")).0 == Some(OsStr::new("true"))
            || matches!(
                command.and_then(OsStr::to_str),
                Some("check" | "clippy" | "test" | "bench")
            )
        {
            return Self(OsStr::new("0"));
        }
        if EnvVar::from((environment, "VMUX_BUILD_PROFILE")).0 == Some(OsStr::new("dev")) {
            return Self(OsStr::new("1"));
        }
        Self(OsStr::new("0"))
    }
}

#[cfg(feature = "development")]
impl<E: AsRef<Environment> + ?Sized, P: AsRef<Path>> TryFrom<(&E, P)> for ProductMetadata {
    type Error = Box<dyn StdError + Send + Sync>;

    fn try_from((environment, root): (&E, P)) -> Result<Self> {
        let mut input = BTreeMap::new();
        for (key, value) in &environment.as_ref().values {
            let Some(name) = key.to_str() else {
                continue;
            };
            if !name.starts_with("VMUX_HOST_") {
                continue;
            }
            let value = value
                .to_str()
                .ok_or_else(|| format!("{name} must be UTF-8"))?;
            input.insert(name.into(), value.into());
        }
        Ok(Self::try_from((root.as_ref(), &input))?)
    }
}

#[cfg(feature = "development")]
#[derive(Clone, Copy)]
pub struct EnvFileLoaded;

#[cfg(feature = "development")]
impl<P: AsRef<Path>> TryFrom<(&mut Environment, P)> for EnvFileLoaded {
    type Error = Box<dyn StdError + Send + Sync>;

    fn try_from((environment, root): (&mut Environment, P)) -> Result<Self> {
        let env_path = root.as_ref().join(".env");
        let text = match String::try_from(vmux_path::BoundedSymlink(
            env_path.as_path(),
            16 * 1024 * 1024,
        )) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self),
            Err(error) => return Err(error.into()),
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let mut bytes = key.bytes();
            let valid = bytes
                .next()
                .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
                && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
            if valid {
                if matches!(
                    key,
                    "VMUX_PROFILE"
                        | "VMUX_TEST"
                        | "VMUX_DATA_DIR"
                        | "VMUX_REMOTE_RELAY_URL"
                        | "VMUX_ACCOUNT_HOST"
                        | "VMUX_ACCOUNT_PORT"
                        | "VMUX_LOCAL_QUIC_FINGERPRINT"
                        | "VMUX_RELEASE_FLAGS_ENDPOINT"
                        | "VMUX_RELEASE_FLAGS_ENVIRONMENT"
                        | "VMUX_FEATURE_ADMIN_ENDPOINT"
                        | "VMUX_FEATURE_ADMIN_ENVIRONMENT"
                        | "VMUX_FEATURE_ADMIN_TOKEN"
                ) && EnvVar::from((&*environment, key)).0.is_some()
                {
                    continue;
                }
                environment.values.insert(key.into(), value.into());
            }
        }
        Ok(Self)
    }
}

#[derive(Clone, Copy)]
pub struct CommandSpec<'a, E: ?Sized, P, R>(pub &'a E, pub P, pub R);

impl<E: AsRef<Environment> + ?Sized, P: AsRef<OsStr>, R: AsRef<Path>> From<CommandSpec<'_, E, P, R>>
    for Command
{
    fn from(CommandSpec(environment, program, root): CommandSpec<'_, E, P, R>) -> Self {
        let mut command = Command::new(program);
        command.env_clear().envs(&environment.as_ref().values);
        command.current_dir(root.as_ref());
        command
    }
}

#[cfg(test)]
mod tests {
    use super::{CargoIncremental, Environment};
    use std::collections::BTreeMap;
    use std::ffi::OsStr;

    #[test]
    fn cargo_incremental_defaults_follow_command_purpose_and_explicit_override() {
        let mut environment = Environment {
            values: BTreeMap::new(),
        };
        environment
            .values
            .insert("VMUX_BUILD_PROFILE".into(), "dev".into());
        assert_eq!(
            CargoIncremental::from((&environment, Some(OsStr::new("build")))).0,
            OsStr::new("1")
        );
        for command in ["test", "clippy", "check", "bench"] {
            assert_eq!(
                CargoIncremental::from((&environment, Some(OsStr::new(command)))).0,
                OsStr::new("0")
            );
        }
        environment.values.insert("CI".into(), "true".into());
        assert_eq!(
            CargoIncremental::from((&environment, Some(OsStr::new("build")))).0,
            OsStr::new("0")
        );
        environment
            .values
            .insert("CARGO_INCREMENTAL".into(), "1".into());
        assert_eq!(
            CargoIncremental::from((&environment, Some(OsStr::new("test")))).0,
            OsStr::new("1")
        );
        environment
            .values
            .insert("CARGO_INCREMENTAL".into(), "0".into());
        assert_eq!(
            CargoIncremental::from((&environment, Some(OsStr::new("build")))).0,
            OsStr::new("0")
        );
    }
}
