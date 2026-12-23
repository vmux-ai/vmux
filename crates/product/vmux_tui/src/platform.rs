use std::env;
#[cfg(feature = "runtime")]
use std::fs::{self, OpenOptions};
use std::io::{self, IsTerminal, Write};
#[cfg(feature = "runtime")]
use std::path::{Path, PathBuf};

#[cfg(feature = "window")]
use bevy::prelude::Entity;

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

pub(super) trait TuiHostOs {
    #[cfg(feature = "runtime")]
    fn prepare_preview_open(path: &Path, options: &mut OpenOptions) -> bool;

    #[cfg(feature = "runtime")]
    fn apply_pipe_open_flags(options: &mut OpenOptions);

    #[cfg(feature = "runtime")]
    fn login_shell() -> Option<String>;

    fn tty_device_path() -> Option<String>;

    fn install_termination_signals();

    fn take_termination_signal() -> Option<i32>;
}

pub(crate) trait TuiPlatform: TuiHostOs {
    #[cfg(feature = "runtime")]
    fn prepare_preview_open(path: &Path, options: &mut OpenOptions) -> bool {
        <Self as TuiHostOs>::prepare_preview_open(path, options)
    }

    #[cfg(feature = "runtime")]
    fn login_shell() -> Option<String> {
        <Self as TuiHostOs>::login_shell()
    }

    fn tty_device_path() -> Option<String> {
        <Self as TuiHostOs>::tty_device_path()
    }

    fn install_termination_signals() {
        <Self as TuiHostOs>::install_termination_signals()
    }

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
        env::var_os("HOME")
            .filter(|value| !value.is_empty())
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

    fn is_tty() -> bool {
        let ci = env::var_os("CI").is_some_and(|value| !value.is_empty());
        let dumb = env::var_os("TERM").is_some_and(|value| value == "dumb");
        let disabled = env::var_os("VMUX_NO_TUI")
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        io::stdin().is_terminal()
            && io::stdout().is_terminal()
            && io::stderr().is_terminal()
            && !ci
            && !dumb
            && !disabled
    }

    fn supports_color() -> bool {
        io::stdout().is_terminal() && env::var_os("NO_COLOR").is_none()
    }

    #[cfg(feature = "runtime")]
    fn write_stdout(text: &str) {
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.flush();
    }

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

    fn write_frame(full_clear: bool, frame: &str) {
        let mut stdout = io::stdout().lock();
        if full_clear {
            let _ = stdout.write_all(b"\x1b[2J");
        }
        let _ = stdout.write_all(frame.as_bytes());
        let _ = stdout.flush();
    }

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
