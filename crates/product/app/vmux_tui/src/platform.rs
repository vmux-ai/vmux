use std::env;
use std::ffi::OsString;
#[cfg(feature = "runtime")]
use std::fs;
#[cfg(feature = "runtime")]
use std::fs::OpenOptions;
#[cfg(feature = "framework")]
use std::io::{self, IsTerminal, Write};
#[cfg(feature = "framework")]
use std::mem;
#[cfg(feature = "runtime")]
use std::path::Path;
use std::path::PathBuf;

#[cfg(feature = "window")]
use bevy_ecs::prelude::Entity;
#[cfg(feature = "framework")]
use bevy_ecs::prelude::Resource;
#[cfg(feature = "runtime")]
use vmux_path::UserHome;
#[cfg(feature = "runtime")]
use vmux_setting::ResolvedScheme;

#[cfg(feature = "window")]
use crate::Rgb;

#[cfg(not(unix))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, not(target_os = "macos")))]
mod posix;
#[cfg(unix)]
mod unix;

#[cfg_attr(feature = "framework", derive(Resource))]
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

#[derive(Clone, Copy)]
pub(crate) struct RegularReadFlags(pub(crate) ());

#[cfg(feature = "runtime")]
#[derive(Clone, Copy)]
pub(crate) struct PreviewOpenPrepared(pub(crate) bool);

#[cfg(feature = "runtime")]
#[derive(Clone, Copy)]
pub(crate) struct PipeOpenFlags(pub(crate) ());

#[cfg(feature = "runtime")]
pub(crate) struct LoginShell(pub(crate) Option<String>);

#[cfg(feature = "framework")]
pub(crate) struct TtyDevicePath(pub(crate) Option<String>);

#[cfg(feature = "framework")]
#[derive(Clone, Copy)]
pub(crate) struct TerminationSignalsInstalled(pub(crate) ());

#[cfg(feature = "framework")]
#[derive(Clone, Copy)]
pub(crate) struct PendingTerminationSignal(pub(crate) Option<i32>);

#[cfg(feature = "window")]
pub(crate) struct WindowPresentRequest<'a> {
    pub(crate) entity: Entity,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) scale: f64,
    pub(crate) bg: Rgb,
    pub(crate) pixels: &'a mut [u8],
}

#[cfg(feature = "window")]
#[derive(Clone, Copy)]
pub(crate) struct WindowPresented(pub(crate) bool);

#[cfg(feature = "runtime")]
#[derive(Clone, Copy)]
pub(crate) struct SystemAppearanceScheme(pub(crate) ResolvedScheme);

#[cfg(feature = "runtime")]
pub(crate) struct HomeDir(pub(crate) PathBuf);

#[cfg(feature = "runtime")]
impl From<()> for HomeDir {
    fn from((): ()) -> Self {
        Self(
            UserHome::try_from(())
                .ok()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/")),
        )
    }
}

#[cfg(all(feature = "runtime", any(target_os = "macos", test)))]
#[derive(Clone, Copy)]
pub(crate) struct PlistDarkStyle(pub(crate) bool);

#[cfg(all(feature = "runtime", any(target_os = "macos", test)))]
impl From<&[u8]> for PlistDarkStyle {
    fn from(bytes: &[u8]) -> Self {
        const KEY: &[u8] = b"AppleInterfaceStyle";
        Self(bytes.windows(KEY.len()).enumerate().any(|(idx, window)| {
            if window != KEY {
                return false;
            }
            let tail = &bytes[idx + KEY.len()..];
            tail.starts_with(b"\x54Dark")
                || tail
                    .first()
                    .is_none_or(|next| !next.is_ascii_alphanumeric())
        }))
    }
}

#[cfg(feature = "runtime")]
pub(crate) struct PipeTargetValidated(pub(crate) ());

#[cfg(feature = "runtime")]
impl TryFrom<&Path> for PipeTargetValidated {
    type Error = String;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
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
        let _ = PipeOpenFlags::from(&mut options);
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
        Ok(Self(()))
    }
}

#[cfg(feature = "framework")]
pub(crate) struct InteractiveTty(pub(crate) bool);

#[cfg(feature = "framework")]
impl From<()> for InteractiveTty {
    fn from((): ()) -> Self {
        let env = TuiEnvConfig::from(ProcessTuiEnv);
        let dumb = env.term.as_deref() == Some("dumb");
        Self(
            io::stdin().is_terminal()
                && io::stdout().is_terminal()
                && io::stderr().is_terminal()
                && !env.ci
                && !dumb
                && !env.no_tui,
        )
    }
}

#[cfg(feature = "framework")]
pub(crate) struct ColorSupported(pub(crate) bool);

#[cfg(feature = "framework")]
impl From<()> for ColorSupported {
    fn from((): ()) -> Self {
        Self(io::stdout().is_terminal() && !TuiEnvConfig::from(ProcessTuiEnv).no_color)
    }
}

#[cfg(feature = "runtime")]
pub(crate) struct StdoutWritten(pub(crate) ());

#[cfg(feature = "runtime")]
impl From<&str> for StdoutWritten {
    fn from(text: &str) -> Self {
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.flush();
        Self(())
    }
}

#[cfg(feature = "framework")]
pub(crate) struct TerminalDimensions(pub(crate) (u16, u16));

#[cfg(feature = "framework")]
impl From<()> for TerminalDimensions {
    fn from((): ()) -> Self {
        let mut ws = unsafe { mem::zeroed::<libc::winsize>() };
        if unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0
            && ws.ws_col > 0
            && ws.ws_row > 0
        {
            Self((ws.ws_col, ws.ws_row))
        } else {
            Self((120, 36))
        }
    }
}

#[cfg(feature = "framework")]
pub(crate) struct TerminalFrameWritten(pub(crate) ());

#[cfg(feature = "framework")]
impl From<(bool, &str)> for TerminalFrameWritten {
    fn from((full_clear, frame): (bool, &str)) -> Self {
        let mut stdout = io::stdout().lock();
        if full_clear {
            let _ = stdout.write_all(b"\x1b[2J");
        }
        let _ = stdout.write_all(frame.as_bytes());
        let _ = stdout.flush();
        Self(())
    }
}

#[cfg(feature = "framework")]
pub(crate) struct TerminalChunkPolled(pub(crate) Option<(Vec<u8>, bool)>);

#[cfg(feature = "framework")]
impl From<(&mut Vec<u8>, i32)> for TerminalChunkPolled {
    fn from((pending, timeout_ms): (&mut Vec<u8>, i32)) -> Self {
        let mut buffer = [0u8; 256];
        let mut pfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        let count = if ready <= 0 {
            0
        } else if (pfd.revents & libc::POLLIN) == 0 {
            if (pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
                return Self(None);
            }
            0
        } else {
            let n = unsafe {
                libc::read(
                    libc::STDIN_FILENO,
                    buffer.as_mut_ptr().cast::<libc::c_void>(),
                    buffer.len(),
                )
            };
            if n > 0 {
                n as usize
            } else if n == 0 {
                return Self(None);
            } else {
                match io::Error::last_os_error().kind() {
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock => 0,
                    _ => return Self(None),
                }
            }
        };
        if count == 0 {
            if pending.is_empty() {
                return Self(Some((Vec::new(), false)));
            }
            return Self(Some((mem::take(pending), true)));
        }
        let mut combined = mem::take(pending);
        let remaining = 4096usize.saturating_sub(combined.len());
        combined.extend_from_slice(&buffer[..count.min(remaining)]);
        Self(Some((combined, false)))
    }
}

#[cfg(all(test, feature = "runtime"))]
mod tests {
    use super::PlistDarkStyle;

    #[test]
    fn auto_light_mode_plist_key_does_not_falsely_report_dark() {
        assert!(
            !PlistDarkStyle::from(
                b"bplist00\x5f\x10\x28AppleInterfaceStyleSwitchesAutomatically\x09".as_slice()
            )
            .0
        );
        assert!(
            PlistDarkStyle::from(b"<key>AppleInterfaceStyle</key><string>Dark</string>".as_slice())
                .0
        );
        assert!(
            PlistDarkStyle::from(b"bplist00\x5f\x10\x13AppleInterfaceStyle\x54Dark".as_slice()).0
        );
    }
}
