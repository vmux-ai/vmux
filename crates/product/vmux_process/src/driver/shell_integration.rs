use std::path::Path;

use crate::shell_integration::Shell;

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
                if std::fs::write(&rc, BASH_RC).is_ok() {
                    Self::prepend_args(
                        args,
                        vec!["--rcfile".to_string(), rc.to_string_lossy().into_owned()],
                    );
                }
            }
            Shell::Zsh => {
                let zdir = dir.join("zsh");
                if std::fs::create_dir_all(&zdir).is_ok()
                    && std::fs::write(zdir.join(".zshenv"), ZSH_ZSHENV).is_ok()
                    && std::fs::write(zdir.join(".zprofile"), ZSH_ZPROFILE).is_ok()
                    && std::fs::write(zdir.join(".zshrc"), ZSH_ZSHRC).is_ok()
                {
                    let orig = env
                        .iter()
                        .find(|(key, _)| key == "ZDOTDIR")
                        .map(|(_, value)| value.clone())
                        .or_else(|| std::env::var("ZDOTDIR").ok())
                        .or_else(|| std::env::var("HOME").ok())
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
                if std::fs::write(&config, Self::nu_config()).is_ok() {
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

    fn nu_config_dir() -> Option<std::path::PathBuf> {
        if let Some(dir) = std::env::var_os("NU_CONFIG_DIR") {
            return Some(std::path::PathBuf::from(dir));
        }
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return Some(std::path::PathBuf::from(xdg).join("nushell"));
        }
        let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
        let base = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else {
            home.join(".config")
        };
        Some(base.join("nushell"))
    }

    fn nu_config() -> String {
        let mut config = String::new();
        if let Some(user) = Self::nu_config_dir().map(|directory| directory.join("config.nu"))
            && user.exists()
        {
            config.push_str(&format!("source \"{}\"\n", user.display()));
        }
        config.push_str(NU_HOOKS);
        config
    }
}
