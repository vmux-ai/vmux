use std::fs::OpenOptions;
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::shell_integration::Shell;

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

const BASH_RC: &str = include_str!("../shell_integration/bash.sh");

const ZSH_ZSHENV: &str = r#"__vmux_zdotdir="$ZDOTDIR"
ZDOTDIR="${__VMUX_ZDOTDIR_ORIG:-$HOME}"
[ -r "$ZDOTDIR/.zshenv" ] && source "$ZDOTDIR/.zshenv"
if [[ -o interactive ]]; then
    __VMUX_ZDOTDIR_ORIG="$ZDOTDIR"
    ZDOTDIR="$__vmux_zdotdir"
fi
unset __vmux_zdotdir
"#;

const ZSH_ZPROFILE: &str = r#"__vmux_zdotdir="$ZDOTDIR"
ZDOTDIR="${__VMUX_ZDOTDIR_ORIG:-$HOME}"
[ -r "$ZDOTDIR/.zprofile" ] && source "$ZDOTDIR/.zprofile"
__VMUX_ZDOTDIR_ORIG="$ZDOTDIR"
ZDOTDIR="$__vmux_zdotdir"
unset __vmux_zdotdir
"#;

const ZSH_ZSHRC: &str = include_str!("../shell_integration/zsh.sh");

const FISH_INIT: &str = include_str!("../shell_integration/fish.fish");

const NU_HOOKS: &str = include_str!("../shell_integration/nu.nu");

pub(crate) struct ShellIntegrationIo;

impl ShellIntegrationIo {
    pub(crate) fn inject(
        command: &str,
        args: &mut Vec<String>,
        env: &mut Vec<(String, String)>,
        dir: &Path,
    ) {
        if args.iter().any(|argument| argument == "-c") {
            return;
        }
        let Some(shell) = Shell::detect(command) else {
            return;
        };
        let _ = std::fs::create_dir_all(dir);
        match shell {
            Shell::Bash => {
                let rc = dir.join("bashrc");
                if Self::write_atomic(&rc, BASH_RC.as_bytes()).is_ok() {
                    Self::prepend_args(
                        args,
                        vec!["--rcfile".to_string(), rc.to_string_lossy().into_owned()],
                    );
                }
            }
            Shell::Zsh => {
                let zdir = dir.join("zsh");
                if std::fs::create_dir_all(&zdir).is_ok()
                    && Self::write_atomic(&zdir.join(".zshenv"), ZSH_ZSHENV.as_bytes()).is_ok()
                    && Self::write_atomic(&zdir.join(".zprofile"), ZSH_ZPROFILE.as_bytes()).is_ok()
                    && Self::write_atomic(&zdir.join(".zshrc"), ZSH_ZSHRC.as_bytes()).is_ok()
                {
                    let isolated = vmux_profile::ProfilePaths::current().isolated();
                    let orig = env
                        .iter()
                        .find(|(key, _)| key == "ZDOTDIR")
                        .or_else(|| env.iter().find(|(key, _)| key == "HOME"))
                        .map(|(_, value)| value.clone())
                        .or_else(|| {
                            (!isolated)
                                .then(|| {
                                    std::env::var("ZDOTDIR")
                                        .ok()
                                        .or_else(|| std::env::var("HOME").ok())
                                })
                                .flatten()
                        })
                        .unwrap_or_default();
                    Self::set_env(env, "__VMUX_ZDOTDIR_ORIG", orig);
                    Self::set_env(env, "ZDOTDIR", zdir.to_string_lossy().into_owned());
                }
            }
            Shell::Fish => {
                let init = FISH_INIT.to_string();
                Self::prepend_args(args, vec!["--init-command".to_string(), init]);
            }
            Shell::Nu => {
                let config = dir.join("config.nu");
                if Self::write_atomic(&config, Self::nu_config(env).as_bytes()).is_ok() {
                    Self::prepend_args(
                        args,
                        vec![
                            "--config".to_string(),
                            config.to_string_lossy().into_owned(),
                        ],
                    );
                }
            }
        }
    }

    fn write_atomic(path: &Path, content: &[u8]) -> io::Result<()> {
        let mut read_opts = OpenOptions::new();
        read_opts.read(true);
        #[cfg(unix)]
        read_opts.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC);
        if let Ok(file) = read_opts.open(path)
            && file.metadata().is_ok_and(|meta| meta.file_type().is_file())
        {
            let mut existing = Vec::new();
            if file
                .take(content.len() as u64 + 1)
                .read_to_end(&mut existing)
                .is_ok()
                && existing == content
            {
                return Ok(());
            }
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("shell-integration");
        let pid = std::process::id();
        for _ in 0..16 {
            let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let temporary = parent.join(format!(".{name}.{pid}.{sequence}.tmp"));
            let mut file = match OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary)
            {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            let result = file
                .write_all(content)
                .and_then(|_| file.sync_all())
                .and_then(|_| {
                    drop(file);
                    std::fs::rename(&temporary, path)
                });
            if result.is_err() {
                let _ = std::fs::remove_file(&temporary);
            }
            return result;
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "exhausted temporary file names for shell integration",
        ))
    }

    fn set_env(env: &mut Vec<(String, String)>, key: &str, value: String) {
        if let Some(entry) = env.iter_mut().find(|(current, _)| current == key) {
            entry.1 = value;
        } else {
            env.push((key.to_string(), value));
        }
    }

    fn prepend_args(args: &mut Vec<String>, mut head: Vec<String>) {
        head.append(args);
        *args = head;
    }

    fn nu_config_dir(env: &[(String, String)]) -> Option<std::path::PathBuf> {
        let isolated = vmux_profile::ProfilePaths::current().isolated();
        let lookup = |name: &str| {
            env.iter()
                .rev()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
                .filter(|value| !value.is_empty())
                .map(std::path::PathBuf::from)
                .or_else(|| {
                    (!isolated)
                        .then(|| {
                            std::env::var_os(name)
                                .filter(|value| !value.is_empty())
                                .map(std::path::PathBuf::from)
                        })
                        .flatten()
                })
        };
        if let Some(dir) = lookup("NU_CONFIG_DIR") {
            return Some(dir);
        }
        if let Some(xdg) = lookup("XDG_CONFIG_HOME") {
            return Some(xdg.join("nushell"));
        }
        let home = lookup("HOME")?;
        let base = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else {
            home.join(".config")
        };
        Some(base.join("nushell"))
    }

    fn nu_config(env: &[(String, String)]) -> String {
        let Some(u) = Self::nu_config_dir(env)
            .map(|d| d.join("config.nu"))
            .filter(|p| std::fs::metadata(p).is_ok())
        else {
            return NU_HOOKS.to_string();
        };
        let escaped = u
            .to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        format!("source \"{escaped}\"\n{NU_HOOKS}")
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;

    use super::*;

    #[test]
    fn shell_integration_writes_atomically_and_skips_unchanged_files() {
        let directory = tempfile::tempdir().unwrap();
        let rc = directory.path().join("bashrc");
        let mut args = Vec::new();
        let mut env = Vec::new();
        ShellIntegrationIo::inject("/bin/bash", &mut args, &mut env, directory.path());
        assert_eq!(std::fs::read_to_string(&rc).unwrap(), BASH_RC);

        #[cfg(unix)]
        let initial_inode = std::fs::metadata(&rc).unwrap().ino();

        args.clear();
        ShellIntegrationIo::inject("/bin/bash", &mut args, &mut env, directory.path());
        assert_eq!(std::fs::read_to_string(&rc).unwrap(), BASH_RC);

        #[cfg(unix)]
        assert_eq!(std::fs::metadata(&rc).unwrap().ino(), initial_inode);

        std::fs::write(&rc, "stale").unwrap();
        #[cfg(unix)]
        let stale_inode = std::fs::metadata(&rc).unwrap().ino();

        args.clear();
        ShellIntegrationIo::inject("/bin/bash", &mut args, &mut env, directory.path());
        assert_eq!(std::fs::read_to_string(&rc).unwrap(), BASH_RC);
        #[cfg(unix)]
        assert_ne!(std::fs::metadata(&rc).unwrap().ino(), stale_inode);

        let leftovers: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn concurrent_shell_integration_inject_never_exposes_truncated_files() {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path().to_path_buf();
        let mut init_args = Vec::new();
        let mut init_env = Vec::new();
        ShellIntegrationIo::inject("/usr/bin/zsh", &mut init_args, &mut init_env, &dir);

        let barrier = std::sync::Arc::new(std::sync::Barrier::new(5));
        let mut handles = Vec::new();
        for _ in 0..4 {
            let dir = dir.clone();
            let barrier = std::sync::Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                for _ in 0..25 {
                    let mut args = Vec::new();
                    let mut env = Vec::new();
                    ShellIntegrationIo::inject("/usr/bin/zsh", &mut args, &mut env, &dir);
                    let content = std::fs::read_to_string(dir.join("zsh/.zshrc")).unwrap();
                    assert_eq!(content, ZSH_ZSHRC);
                }
            }));
        }
        barrier.wait();
        for _ in 0..50 {
            let content = std::fs::read_to_string(dir.join("zsh/.zshrc")).unwrap();
            assert_eq!(content, ZSH_ZSHRC);
        }
        for handle in handles {
            handle.join().unwrap();
        }
    }
}
