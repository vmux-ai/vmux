use std::env;
use std::ffi::OsString;
#[cfg(feature = "runtime")]
use std::fs;
use std::fs::OpenOptions;
#[cfg(feature = "framework")]
use std::io::{self, IsTerminal, Write};
#[cfg(feature = "runtime")]
use std::path::Path;
use std::path::PathBuf;

#[cfg(feature = "window")]
use bevy_ecs::prelude::Entity;

#[cfg(feature = "window")]
use crate::Rgb;

#[cfg(feature = "runtime")]
pub(crate) use TuiPlatform as WorkspacePlatform;
#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use posix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, not(target_os = "macos")))]
mod posix;
#[cfg(unix)]
mod unix;

#[cfg_attr(feature = "framework", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TuiEnvConfig {
    pub(crate) home: Option<OsString>,
    pub(crate) cli_tui_config: Option<PathBuf>,
    pub(crate) settings_path: Option<PathBuf>,
    pub(crate) tui_bar: Option<String>,
    pub(crate) tui_theme: Option<String>,
    #[cfg(feature = "framework")]
    pub(crate) ci: bool,
    #[cfg(feature = "framework")]
    pub(crate) term: Option<String>,
    #[cfg(feature = "framework")]
    pub(crate) colorterm: Option<String>,
    #[cfg(feature = "framework")]
    pub(crate) ssh_connection: Option<String>,
    #[cfg(feature = "framework")]
    pub(crate) ssh_tty: Option<String>,
    #[cfg(feature = "framework")]
    pub(crate) xdg_vtnr: Option<String>,
    #[cfg(feature = "framework")]
    pub(crate) no_color: bool,
    #[cfg(feature = "framework")]
    pub(crate) no_tui: bool,
    #[cfg(feature = "framework")]
    pub(crate) login_session: bool,
    #[cfg(feature = "framework")]
    pub(crate) ascii_box: bool,
    #[cfg(feature = "runtime")]
    pub(crate) process_id: Option<String>,
    #[cfg(feature = "runtime")]
    pub(crate) shell_override: Option<String>,
}

pub(crate) struct ProcessTuiEnv;

impl From<ProcessTuiEnv> for TuiEnvConfig {
    fn from(_: ProcessTuiEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in env::vars_os() {
            let Some(name) = key.to_str() else {
                continue;
            };
            match name {
                "HOME" => config.home = Some(value),
                "VMUX_CLI_TUI_CONFIG" if !value.is_empty() => {
                    config.cli_tui_config = Some(PathBuf::from(value));
                }
                "VMUX_SETTINGS_PATH" if !value.is_empty() => {
                    config.settings_path = Some(PathBuf::from(value));
                }
                "VMUX_TUI_BAR" => config.tui_bar = value.into_string().ok(),
                "VMUX_TUI_THEME" => config.tui_theme = value.into_string().ok(),
                #[cfg(feature = "framework")]
                "CI" => config.ci = !value.is_empty(),
                #[cfg(feature = "framework")]
                "TERM" => config.term = value.into_string().ok(),
                #[cfg(feature = "framework")]
                "COLORTERM" => config.colorterm = value.into_string().ok(),
                #[cfg(feature = "framework")]
                "SSH_CONNECTION" => config.ssh_connection = value.into_string().ok(),
                #[cfg(feature = "framework")]
                "SSH_TTY" => config.ssh_tty = value.into_string().ok(),
                #[cfg(feature = "framework")]
                "XDG_VTNR" => config.xdg_vtnr = value.into_string().ok(),
                #[cfg(feature = "framework")]
                "NO_COLOR" => config.no_color = true,
                #[cfg(feature = "framework")]
                "VMUX_NO_TUI" => {
                    config.no_tui = value == "1" || value.eq_ignore_ascii_case("true");
                }
                #[cfg(feature = "framework")]
                "VMUX_LOGIN_SESSION" => {
                    config.login_session = value == "1" || value.eq_ignore_ascii_case("true");
                }
                #[cfg(feature = "framework")]
                "VMUX_ASCII_BOX" => {
                    config.ascii_box = value == "1" || value.eq_ignore_ascii_case("true");
                }
                #[cfg(feature = "runtime")]
                "VMUX_PROCESS_ID" => config.process_id = value.into_string().ok(),
                #[cfg(feature = "runtime")]
                "VMUX_SHELL" => {
                    config.shell_override = value
                        .into_string()
                        .ok()
                        .filter(|shell| !shell.trim().is_empty());
                }
                _ => {}
            }
        }
        config
    }
}

pub(super) trait TuiHostOs {
    fn apply_regular_read_flags(options: &mut OpenOptions);

    #[cfg(feature = "runtime")]
    fn prepare_preview_open(path: &Path, options: &mut OpenOptions) -> bool;

    #[cfg(feature = "runtime")]
    fn apply_pipe_open_flags(options: &mut OpenOptions);

    #[cfg(feature = "runtime")]
    fn login_shell() -> Option<String>;

    #[cfg(feature = "framework")]
    fn tty_device_path() -> Option<String>;

    #[cfg(feature = "framework")]
    fn install_termination_signals();

    #[cfg(feature = "framework")]
    fn take_termination_signal() -> Option<i32>;
}

pub(crate) trait TuiPlatform: TuiHostOs {
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        <Self as TuiHostOs>::apply_regular_read_flags(options)
    }

    #[cfg(feature = "runtime")]
    fn prepare_preview_open(path: &Path, options: &mut OpenOptions) -> bool {
        <Self as TuiHostOs>::prepare_preview_open(path, options)
    }

    #[cfg(feature = "runtime")]
    fn login_shell() -> Option<String> {
        <Self as TuiHostOs>::login_shell()
    }

    #[cfg(feature = "framework")]
    fn tty_device_path() -> Option<String> {
        <Self as TuiHostOs>::tty_device_path()
    }

    #[cfg(feature = "framework")]
    fn install_termination_signals() {
        <Self as TuiHostOs>::install_termination_signals()
    }

    #[cfg(feature = "framework")]
    fn take_termination_signal() -> Option<i32> {
        <Self as TuiHostOs>::take_termination_signal()
    }

    #[cfg(feature = "window")]
    fn present_window(
        entity: Entity,
        width: usize,
        height: usize,
        scale: f64,
        bg: Rgb,
        pixels: &mut [u8],
    ) -> bool;

    #[cfg(feature = "runtime")]
    fn detect_system_appearance() -> vmux_setting::ResolvedScheme {
        vmux_setting::ResolvedScheme::Dark
    }

    #[cfg(feature = "runtime")]
    fn home_dir() -> PathBuf {
        vmux_path::UserHome::current()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    #[cfg(all(feature = "runtime", any(target_os = "macos", test)))]
    fn plist_has_dark_style(bytes: &[u8]) -> bool {
        const KEY: &[u8] = b"AppleInterfaceStyle";
        bytes.windows(KEY.len()).enumerate().any(|(idx, window)| {
            if window != KEY {
                return false;
            }
            let tail = &bytes[idx + KEY.len()..];
            tail.starts_with(b"\x54Dark")
                || tail
                    .first()
                    .is_none_or(|next| !next.is_ascii_alphanumeric())
        })
    }

    #[cfg(feature = "runtime")]
    fn validate_pipe_target(path: &Path) -> Result<(), String> {
        if let Ok(meta) = fs::symlink_metadata(path)
            && !meta.file_type().is_file()
            && !meta.file_type().is_symlink()
        {
            return Err(format!(
                "pipe-pane destination is not a regular file: {}",
                path.display()
            ));
        }
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        <Self as TuiHostOs>::apply_pipe_open_flags(&mut options);
        let file = options
            .open(path)
            .map_err(|error| format!("cannot open pipe-pane target {}: {error}", path.display()))?;
        let meta = file.metadata().map_err(|error| {
            format!(
                "cannot inspect pipe-pane target {}: {error}",
                path.display()
            )
        })?;
        if !meta.file_type().is_file() {
            return Err(format!(
                "pipe-pane destination is not a regular file: {}",
                path.display()
            ));
        }
        Ok(())
    }

    #[cfg(feature = "framework")]
    fn is_tty() -> bool {
        let env = TuiEnvConfig::from(ProcessTuiEnv);
        let dumb = env.term.as_deref() == Some("dumb");
        io::stdin().is_terminal()
            && io::stdout().is_terminal()
            && io::stderr().is_terminal()
            && !env.ci
            && !dumb
            && !env.no_tui
    }

    #[cfg(feature = "framework")]
    fn supports_color() -> bool {
        io::stdout().is_terminal() && !TuiEnvConfig::from(ProcessTuiEnv).no_color
    }

    #[cfg(feature = "runtime")]
    fn write_stdout(text: &str) {
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.flush();
    }

    #[cfg(feature = "framework")]
    fn terminal_size() -> (u16, u16) {
        let mut ws = unsafe { std::mem::zeroed::<libc::winsize>() };
        if unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0
            && ws.ws_col > 0
            && ws.ws_row > 0
        {
            (ws.ws_col, ws.ws_row)
        } else {
            (120, 36)
        }
    }

    #[cfg(feature = "framework")]
    fn write_frame(full_clear: bool, frame: &str) {
        let mut stdout = io::stdout().lock();
        if full_clear {
            let _ = stdout.write_all(b"\x1b[2J");
        }
        let _ = stdout.write_all(frame.as_bytes());
        let _ = stdout.flush();
    }

    #[cfg(feature = "framework")]
    fn poll_stdin(buffer: &mut [u8], timeout_ms: i32) -> Option<usize> {
        let mut pfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if ready <= 0 {
            return Some(0);
        }
        if (pfd.revents & libc::POLLIN) == 0 {
            if (pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
                return None;
            }
            return Some(0);
        }
        let n = unsafe {
            libc::read(
                libc::STDIN_FILENO,
                buffer.as_mut_ptr().cast::<libc::c_void>(),
                buffer.len(),
            )
        };
        if n > 0 {
            Some(n as usize)
        } else if n == 0 {
            None
        } else {
            match io::Error::last_os_error().kind() {
                io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock => Some(0),
                _ => None,
            }
        }
    }

    #[cfg(feature = "framework")]
    fn poll_terminal_chunk(pending: &mut Vec<u8>, timeout_ms: i32) -> Option<(Vec<u8>, bool)> {
        let mut buffer = [0u8; 256];
        let count = Self::poll_stdin(&mut buffer, timeout_ms)?;
        if count == 0 {
            if pending.is_empty() {
                return Some((Vec::new(), false));
            }
            return Some((std::mem::take(pending), true));
        }
        let mut combined = std::mem::take(pending);
        let remaining = 4096usize.saturating_sub(combined.len());
        combined.extend_from_slice(&buffer[..count.min(remaining)]);
        Some((combined, false))
    }
}

#[cfg(all(test, feature = "runtime"))]
mod tests {
    use super::{Host, TuiPlatform};

    #[test]
    fn auto_light_mode_plist_key_does_not_falsely_report_dark() {
        assert!(!Host::plist_has_dark_style(
            b"bplist00\x5f\x10\x28AppleInterfaceStyleSwitchesAutomatically\x09"
        ));
        assert!(Host::plist_has_dark_style(
            b"<key>AppleInterfaceStyle</key><string>Dark</string>"
        ));
        assert!(Host::plist_has_dark_style(
            b"bplist00\x5f\x10\x13AppleInterfaceStyle\x54Dark"
        ));
    }
}
