use bevy_ecs::prelude::{Component, Resource};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TtySessionMode {
    #[default]
    Interactive,
    LinuxVirtualConsole,
    SshLogin,
    Headless,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalColorProfile {
    #[default]
    TrueColor,
    Ansi256,
    Ansi16,
    Monochrome,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoxDrawingMode {
    #[default]
    Unicode,
    Ascii,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct TtyEnvironment {
    pub term: Option<String>,
    pub colorterm: Option<String>,
    pub ssh_connection: Option<String>,
    pub ssh_tty: Option<String>,
    pub xdg_vtnr: Option<String>,
    pub no_color: bool,
    pub vmux_login_session: bool,
    pub tty_device: Option<String>,
    pub is_tty: bool,
    pub login_session_flag: bool,
    pub no_mouse_flag: bool,
    pub ascii_box_flag: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct TtySessionProfile {
    pub mode: TtySessionMode,
    pub color_profile: TerminalColorProfile,
    pub box_drawing: BoxDrawingMode,
    pub login_session: bool,
    pub term: Option<String>,
    pub tty_device: Option<String>,
    pub supports_synchronized_output: bool,
    pub supports_kitty_keyboard: bool,
    pub supports_mouse_sgr: bool,
    pub supports_osc_hyperlinks: bool,
    pub supports_graphics_protocols: bool,
}

impl Default for TtySessionProfile {
    fn default() -> Self {
        Self {
            mode: TtySessionMode::Interactive,
            color_profile: TerminalColorProfile::TrueColor,
            box_drawing: BoxDrawingMode::Unicode,
            login_session: false,
            term: None,
            tty_device: None,
            supports_synchronized_output: true,
            supports_kitty_keyboard: true,
            supports_mouse_sgr: true,
            supports_osc_hyperlinks: true,
            supports_graphics_protocols: true,
        }
    }
}

impl From<TtyEnvironment> for TtySessionProfile {
    fn from(env: TtyEnvironment) -> Self {
        Self::from(&env)
    }
}

impl From<&TtyEnvironment> for TtySessionProfile {
    fn from(env: &TtyEnvironment) -> Self {
        let term_lower = env
            .term
            .as_deref()
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty());
        let colorterm_lower = env
            .colorterm
            .as_deref()
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty());
        let is_truecolor_env = matches!(colorterm_lower.as_deref(), Some("truecolor" | "24bit"));
        let is_ssh = env
            .ssh_connection
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
            || env
                .ssh_tty
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty());
        let is_linux_vt_device = env.tty_device.as_deref().is_some_and(|device| {
            device
                .trim()
                .strip_prefix("/dev/tty")
                .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_digit()))
        });
        let has_xdg_vtnr = env.xdg_vtnr.as_deref().is_some_and(|value| {
            let trimmed = value.trim();
            !trimmed.is_empty() && trimmed.chars().all(|ch| ch.is_ascii_digit())
        });
        let is_dumb = term_lower.as_deref() == Some("dumb");
        let is_basic_vt = matches!(
            term_lower.as_deref(),
            Some("vt100" | "vt102" | "vt220" | "ansi")
        );
        let is_linux_console_term = matches!(
            term_lower.as_deref(),
            Some("linux" | "linux-16color" | "con80x25" | "fbterm")
        );
        let is_linux_vt = !is_ssh
            && (is_linux_console_term
                || is_linux_vt_device
                || (has_xdg_vtnr && term_lower.as_deref().is_none_or(|t| t == "linux")));
        let mode = if !env.is_tty {
            TtySessionMode::Headless
        } else if is_ssh {
            TtySessionMode::SshLogin
        } else if is_linux_vt {
            TtySessionMode::LinuxVirtualConsole
        } else {
            TtySessionMode::Interactive
        };
        let is_modern_truecolor_term = term_lower.as_deref().is_some_and(|term| {
            term.ends_with("-direct")
                || matches!(
                    term,
                    "kitty" | "xterm-kitty" | "wezterm" | "xterm-ghostty" | "foot" | "alacritty"
                )
        });
        let is_256color_term = term_lower
            .as_deref()
            .is_some_and(|term| term.contains("256color"));
        let color_profile = if env.no_color || is_dumb {
            TerminalColorProfile::Monochrome
        } else if (is_linux_vt || is_basic_vt) && !is_truecolor_env {
            TerminalColorProfile::Ansi16
        } else if is_truecolor_env || is_modern_truecolor_term {
            TerminalColorProfile::TrueColor
        } else if is_256color_term {
            TerminalColorProfile::Ansi256
        } else {
            TerminalColorProfile::Ansi16
        };
        let constrained_console = is_linux_vt || is_basic_vt || is_dumb;
        let box_drawing = if env.ascii_box_flag || (constrained_console && !is_truecolor_env) {
            BoxDrawingMode::Ascii
        } else {
            BoxDrawingMode::Unicode
        };
        let supports_modern = !constrained_console && mode != TtySessionMode::Headless;
        Self {
            mode,
            color_profile,
            box_drawing,
            login_session: env.login_session_flag || env.vmux_login_session,
            term: env.term.clone(),
            tty_device: env.tty_device.clone(),
            supports_synchronized_output: supports_modern,
            supports_kitty_keyboard: supports_modern,
            supports_mouse_sgr: supports_modern && !env.no_mouse_flag,
            supports_osc_hyperlinks: supports_modern,
            supports_graphics_protocols: supports_modern && mode == TtySessionMode::Interactive,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TtyTerminalModes {
    pub mouse_sgr: bool,
    pub mouse_motion: bool,
    pub kitty_keyboard: bool,
    pub alt_screen: bool,
    pub install_signal_handlers: bool,
}

impl Default for TtyTerminalModes {
    fn default() -> Self {
        Self {
            mouse_sgr: true,
            mouse_motion: false,
            kitty_keyboard: true,
            alt_screen: true,
            install_signal_handlers: true,
        }
    }
}

impl From<(&TtySessionProfile, bool)> for TtyTerminalModes {
    fn from((profile, mouse_motion): (&TtySessionProfile, bool)) -> Self {
        let is_dumb = profile
            .term
            .as_deref()
            .is_some_and(|term| term.trim().eq_ignore_ascii_case("dumb"));
        Self {
            mouse_sgr: profile.supports_mouse_sgr,
            mouse_motion: profile.supports_mouse_sgr && mouse_motion,
            kitty_keyboard: profile.supports_kitty_keyboard,
            alt_screen: profile.mode != TtySessionMode::Headless && !is_dumb,
            install_signal_handlers: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalEnterSequence(pub String);

impl From<TtyTerminalModes> for TerminalEnterSequence {
    fn from(modes: TtyTerminalModes) -> Self {
        let mut out = String::new();
        if modes.alt_screen {
            out.push_str("\x1b[?1049h");
        }
        if modes.mouse_sgr {
            out.push_str("\x1b[?1000h");
            if modes.mouse_motion {
                out.push_str("\x1b[?1003h");
            } else {
                out.push_str("\x1b[?1002h");
            }
            out.push_str("\x1b[?1006h");
        }
        if modes.kitty_keyboard {
            out.push_str("\x1b[>1u");
        }
        out.push_str("\x1b[2J\x1b[H\x1b[?25l");
        Self(out)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalExitSequence(pub String);

impl From<TtyTerminalModes> for TerminalExitSequence {
    fn from(modes: TtyTerminalModes) -> Self {
        let mut out = String::new();
        if modes.kitty_keyboard {
            out.push_str("\x1b[<u");
        }
        if modes.mouse_sgr {
            out.push_str("\x1b[?1006l");
            if modes.mouse_motion {
                out.push_str("\x1b[?1003l");
            } else {
                out.push_str("\x1b[?1002l");
            }
            out.push_str("\x1b[?1000l");
        }
        out.push_str("\x1b[?25h");
        if modes.alt_screen {
            out.push_str("\x1b[?1049l");
        }
        out.push_str("\x1b[0m");
        Self(out)
    }
}
