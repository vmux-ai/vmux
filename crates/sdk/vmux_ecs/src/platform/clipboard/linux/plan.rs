#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DisplaySession {
    Wayland,
    WaylandWithX11,
    X11,
    Headless,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClipboardTool {
    WlClipboard,
    Xclip,
    Xsel,
}

type Op = ClipboardOperation;

const WL: ClipboardTool = ClipboardTool::WlClipboard;
const XC: ClipboardTool = ClipboardTool::Xclip;
const XS: ClipboardTool = ClipboardTool::Xsel;
const SPECS: &[(ClipboardTool, ClipboardOperation, &str, &[&str])] = &[
    (
        WL,
        Op::WriteText,
        "wl-copy",
        &["--type", "text/plain;charset=utf-8"],
    ),
    (
        WL,
        Op::ReadText,
        "wl-paste",
        &["--no-newline", "--type", "text/plain;charset=utf-8"],
    ),
    (WL, Op::ReadText, "wl-paste", &["--no-newline"]),
    (WL, Op::WriteHtml, "wl-copy", &["--type", "text/html"]),
    (
        WL,
        Op::ReadHtml,
        "wl-paste",
        &["--no-newline", "--type", "text/html"],
    ),
    (WL, Op::ListTypes, "wl-paste", &["--list-types"]),
    (WL, Op::ReadImagePng, "wl-paste", &["--type", "image/png"]),
    (
        WL,
        Op::ReadUriList,
        "wl-paste",
        &["--no-newline", "--type", "text/uri-list"],
    ),
    (
        XC,
        Op::WriteText,
        "xclip",
        &["-selection", "clipboard", "-in"],
    ),
    (
        XC,
        Op::ReadText,
        "xclip",
        &["-selection", "clipboard", "-target", "UTF8_STRING", "-out"],
    ),
    (
        XC,
        Op::ReadText,
        "xclip",
        &["-selection", "clipboard", "-out"],
    ),
    (
        XC,
        Op::WriteHtml,
        "xclip",
        &["-selection", "clipboard", "-target", "text/html", "-in"],
    ),
    (
        XC,
        Op::ReadHtml,
        "xclip",
        &["-selection", "clipboard", "-target", "text/html", "-out"],
    ),
    (
        XC,
        Op::ListTypes,
        "xclip",
        &["-selection", "clipboard", "-target", "TARGETS", "-out"],
    ),
    (
        XC,
        Op::ReadImagePng,
        "xclip",
        &["-selection", "clipboard", "-target", "image/png", "-out"],
    ),
    (
        XC,
        Op::ReadUriList,
        "xclip",
        &[
            "-selection",
            "clipboard",
            "-target",
            "text/uri-list",
            "-out",
        ],
    ),
    (XS, Op::WriteText, "xsel", &["--clipboard", "--input"]),
    (XS, Op::ReadText, "xsel", &["--clipboard", "--output"]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClipboardOperation {
    WriteText,
    ReadText,
    WriteHtml,
    ReadHtml,
    ListTypes,
    ReadImagePng,
    ReadUriList,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct SessionEnv<'a> {
    pub(super) wayland_display: Option<&'a str>,
    pub(super) display: Option<&'a str>,
}

impl From<SessionEnv<'_>> for DisplaySession {
    fn from(env: SessionEnv<'_>) -> Self {
        let has_wayland = env
            .wayland_display
            .is_some_and(|value| !value.trim().is_empty());
        let has_x11 = env.display.is_some_and(|value| !value.trim().is_empty());
        match (has_wayland, has_x11) {
            (true, true) => Self::WaylandWithX11,
            (true, false) => Self::Wayland,
            (false, true) => Self::X11,
            (false, false) => Self::Headless,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AvailableTools {
    pub(super) wl_copy: bool,
    pub(super) wl_paste: bool,
    pub(super) xclip: bool,
    pub(super) xsel: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandSpec {
    pub(super) tool: ClipboardTool,
    pub(super) program: &'static str,
    pub(super) args: &'static [&'static str],
}

#[cfg(test)]
impl CommandSpec {
    pub(super) const fn new(
        tool: ClipboardTool,
        program: &'static str,
        args: &'static [&'static str],
    ) -> Self {
        Self {
            tool,
            program,
            args,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CommandPlan {
    pub(super) session: DisplaySession,
    pub(super) commands: Vec<CommandSpec>,
    pub(super) diagnostic: Option<&'static str>,
}

impl From<(SessionEnv<'_>, AvailableTools, ClipboardOperation)> for CommandPlan {
    fn from((env, tools, operation): (SessionEnv<'_>, AvailableTools, ClipboardOperation)) -> Self {
        let session = DisplaySession::from(env);
        let mut commands = Vec::new();
        let is_write = matches!(operation, Op::WriteText | Op::WriteHtml);
        let is_text = matches!(operation, Op::WriteText | Op::ReadText);
        let allow_wayland = matches!(
            session,
            DisplaySession::Wayland | DisplaySession::WaylandWithX11
        );
        let allow_x11 = matches!(
            session,
            DisplaySession::X11 | DisplaySession::WaylandWithX11
        );

        let selected = [
            (
                allow_wayland && ((is_write && tools.wl_copy) || (!is_write && tools.wl_paste)),
                WL,
            ),
            (allow_x11 && tools.xclip, XC),
            (allow_x11 && tools.xsel && is_text, XS),
        ];
        for (enabled, selected_tool) in selected {
            if !enabled {
                continue;
            }
            for &(tool, op, program, args) in SPECS {
                if tool == selected_tool && op == operation {
                    commands.push(CommandSpec {
                        tool,
                        program,
                        args,
                    });
                }
            }
        }

        let diagnostic = commands.is_empty().then_some(match (session, is_text) {
            (DisplaySession::Headless, _) => {
                "no Linux display server detected (neither WAYLAND_DISPLAY nor DISPLAY is set)"
            }
            (DisplaySession::Wayland, _) => {
                "Wayland clipboard helper missing (install wl-clipboard for wl-copy/wl-paste)"
            }
            (DisplaySession::WaylandWithX11, true) => {
                "no clipboard helper found for Wayland/X11 (install wl-clipboard, xclip, or xsel)"
            }
            (DisplaySession::WaylandWithX11, false) => {
                "no MIME-capable clipboard helper found for Wayland/X11 (install wl-clipboard or xclip)"
            }
            (DisplaySession::X11, true) => "no X11 clipboard helper found (install xclip or xsel)",
            (DisplaySession::X11, false) => {
                "no MIME-capable X11 clipboard helper found (install xclip; xsel supports plain text only)"
            }
        });

        Self {
            session,
            commands,
            diagnostic,
        }
    }
}
