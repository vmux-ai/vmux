use std::path::Path;
#[cfg(target_os = "linux")]
use std::{
    env,
    ffi::OsStr,
    io::{ErrorKind, Write},
    path::PathBuf,
    process::{Command, Stdio},
};

#[cfg(target_os = "linux")]
use tracing::{debug, warn};

use super::Clipboard;
#[cfg(target_os = "linux")]
use super::{
    ClipboardHasImage, ClipboardHtmlRead, ClipboardHtmlWrite, ClipboardImageFilePath,
    ClipboardImagePng, ClipboardImageTiff, ClipboardQuery, ClipboardTextRead, ClipboardTextWrite,
};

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

impl ClipboardTool {
    fn push_specs(self, operation: ClipboardOperation, out: &mut Vec<CommandSpec>) {
        for &(tool, op, program, args) in SPECS {
            if tool == self && op == operation {
                out.push(CommandSpec {
                    tool,
                    program,
                    args,
                });
            }
        }
    }
}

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

#[cfg(target_os = "linux")]
impl AvailableTools {
    fn detect(path: Option<&OsStr>) -> Self {
        let dirs: Vec<PathBuf> = path
            .map(|raw| env::split_paths(raw).collect())
            .unwrap_or_else(|| vec![PathBuf::from("/usr/bin"), PathBuf::from("/bin")]);
        let present = |name: &str| {
            dirs.iter().any(|dir| dir.join(name).is_file())
                || Path::new("/usr/bin").join(name).is_file()
        };
        Self {
            wl_copy: present("wl-copy"),
            wl_paste: present("wl-paste"),
            xclip: present("xclip"),
            xsel: present("xsel"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandSpec {
    pub(super) tool: ClipboardTool,
    pub(super) program: &'static str,
    pub(super) args: &'static [&'static str],
}

impl CommandSpec {
    #[cfg(test)]
    const fn new(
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

    #[cfg(target_os = "linux")]
    fn write_stdin(&self, bytes: &[u8]) -> bool {
        let spawn = |program: &Path| {
            Command::new(program)
                .args(self.args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        };
        let spawned = spawn(Path::new(self.program)).or_else(|error| {
            if error.kind() == ErrorKind::NotFound {
                spawn(&Path::new("/usr/bin").join(self.program))
            } else {
                Err(error)
            }
        });
        match spawned {
            Ok(mut child) => {
                if let Some(mut stdin) = child.stdin.take()
                    && stdin.write_all(bytes).is_err()
                {
                    let _ = child.wait();
                    return false;
                }
                if child.wait().is_ok_and(|status| status.success()) {
                    return true;
                }
                warn!(
                    tool = ?self.tool,
                    program = self.program,
                    "clipboard helper exited with non-zero status"
                );
                false
            }
            Err(error) => {
                warn!(
                    tool = ?self.tool,
                    program = self.program,
                    "clipboard helper failed to spawn: {error}"
                );
                false
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn read_stdout(&self) -> Option<Vec<u8>> {
        let run = |program: &Path| {
            Command::new(program)
                .args(self.args)
                .stdin(Stdio::null())
                .output()
        };
        let output = run(Path::new(self.program))
            .or_else(|error| {
                if error.kind() == ErrorKind::NotFound {
                    run(&Path::new("/usr/bin").join(self.program))
                } else {
                    Err(error)
                }
            })
            .ok()?;
        if !output.status.success() {
            debug!(
                tool = ?self.tool,
                program = self.program,
                "clipboard helper read exited with non-zero status"
            );
            return None;
        }
        Some(output.stdout)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CommandPlan {
    pub(super) session: DisplaySession,
    pub(super) commands: Vec<CommandSpec>,
    pub(super) diagnostic: Option<&'static str>,
}

impl CommandPlan {
    pub(super) fn from_env(env: SessionEnv<'_>, tools: AvailableTools, operation: Op) -> Self {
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

        if allow_wayland && ((is_write && tools.wl_copy) || (!is_write && tools.wl_paste)) {
            WL.push_specs(operation, &mut commands);
        }
        if allow_x11 && tools.xclip {
            XC.push_specs(operation, &mut commands);
        }
        if allow_x11 && tools.xsel && is_text {
            XS.push_specs(operation, &mut commands);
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

    #[cfg(target_os = "linux")]
    fn detect(operation: ClipboardOperation) -> Self {
        let mut wayland = None;
        let mut display = None;
        let mut path = None;
        for (key, value) in env::vars_os() {
            if key == "WAYLAND_DISPLAY" {
                wayland = value.into_string().ok();
            } else if key == "DISPLAY" {
                display = value.into_string().ok();
            } else if key == "PATH" {
                path = Some(value);
            }
        }
        Self::from_env(
            SessionEnv {
                wayland_display: wayland.as_deref(),
                display: display.as_deref(),
            },
            AvailableTools::detect(path.as_deref()),
            operation,
        )
    }

    #[cfg(target_os = "linux")]
    fn write_bytes(&self, bytes: &[u8]) -> bool {
        if let Some(diagnostic) = self.diagnostic {
            warn!(session = ?self.session, "{diagnostic}");
            return false;
        }
        self.commands.iter().any(|spec| spec.write_stdin(bytes))
    }

    #[cfg(target_os = "linux")]
    fn read_bytes(&self) -> Option<Vec<u8>> {
        if let Some(diagnostic) = self.diagnostic {
            debug!(session = ?self.session, "{diagnostic}");
            return None;
        }
        self.commands.iter().find_map(CommandSpec::read_stdout)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MimeOfferings(pub(super) String);

impl From<Vec<u8>> for MimeOfferings {
    fn from(bytes: Vec<u8>) -> Self {
        Self(String::from_utf8_lossy(&bytes).into_owned())
    }
}

impl MimeOfferings {
    pub(super) fn has_mime(&self, target: &str) -> bool {
        self.0
            .lines()
            .map(str::trim)
            .any(|line| line.eq_ignore_ascii_case(target))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct UriListImagePath(pub(super) String);

impl TryFrom<&str> for UriListImagePath {
    type Error = ();

    fn try_from(uri_list: &str) -> Result<Self, Self::Error> {
        for raw_line in uri_list.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let raw_path = if let Some(rest) = line.strip_prefix("file://localhost/") {
                format!("/{rest}")
            } else if let Some(rest) = line.strip_prefix("file://") {
                if !rest.starts_with('/') {
                    continue;
                }
                rest.to_owned()
            } else {
                continue;
            };
            let bytes = raw_path.as_bytes();
            let mut decoded = Vec::with_capacity(bytes.len());
            let mut index = 0;
            while index < bytes.len() {
                if bytes[index] == b'%'
                    && index + 2 < bytes.len()
                    && let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3])
                    && let Ok(value) = u8::from_str_radix(hex, 16)
                {
                    decoded.push(value);
                    index += 3;
                    continue;
                }
                decoded.push(bytes[index]);
                index += 1;
            }
            let Ok(path_str) = String::from_utf8(decoded) else {
                continue;
            };
            if Clipboard::is_image_path(Path::new(&path_str)) {
                return Ok(Self(path_str));
            }
        }
        Err(())
    }
}

#[cfg(target_os = "linux")]
impl From<&str> for ClipboardTextWrite {
    fn from(text: &str) -> Self {
        Self(CommandPlan::detect(Op::WriteText).write_bytes(text.as_bytes()))
    }
}

#[cfg(target_os = "linux")]
impl From<ClipboardQuery> for ClipboardTextRead {
    fn from(_: ClipboardQuery) -> Self {
        Self(
            CommandPlan::detect(Op::ReadText)
                .read_bytes()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        )
    }
}

#[cfg(target_os = "linux")]
impl From<&str> for ClipboardHtmlWrite {
    fn from(html: &str) -> Self {
        Self(CommandPlan::detect(Op::WriteHtml).write_bytes(html.as_bytes()))
    }
}

#[cfg(target_os = "linux")]
impl From<ClipboardQuery> for ClipboardHtmlRead {
    fn from(_: ClipboardQuery) -> Self {
        Self(
            CommandPlan::detect(Op::ReadHtml)
                .read_bytes()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        )
    }
}

#[cfg(target_os = "linux")]
impl From<ClipboardQuery> for ClipboardHasImage {
    fn from(_: ClipboardQuery) -> Self {
        Self(
            CommandPlan::detect(Op::ListTypes)
                .read_bytes()
                .is_some_and(|bytes| MimeOfferings::from(bytes).has_mime("image/png")),
        )
    }
}

#[cfg(target_os = "linux")]
impl From<ClipboardQuery> for ClipboardImagePng {
    fn from(_: ClipboardQuery) -> Self {
        Self(
            CommandPlan::detect(Op::ReadImagePng)
                .read_bytes()
                .filter(|bytes| !bytes.is_empty()),
        )
    }
}

#[cfg(target_os = "linux")]
impl From<ClipboardQuery> for ClipboardImageTiff {
    fn from(_: ClipboardQuery) -> Self {
        Self(None)
    }
}

#[cfg(target_os = "linux")]
impl From<ClipboardQuery> for ClipboardImageFilePath {
    fn from(_: ClipboardQuery) -> Self {
        Self(
            CommandPlan::detect(Op::ReadUriList)
                .read_bytes()
                .and_then(|bytes| {
                    UriListImagePath::try_from(String::from_utf8_lossy(&bytes).as_ref())
                        .ok()
                        .map(|path| path.0)
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_tools() -> AvailableTools {
        AvailableTools {
            wl_copy: true,
            wl_paste: true,
            xclip: true,
            xsel: true,
        }
    }

    #[test]
    fn session_detection_classifies_wayland_x11_dual_and_headless() {
        assert_eq!(
            DisplaySession::from(SessionEnv {
                wayland_display: Some("wayland-0"),
                display: None,
            }),
            DisplaySession::Wayland
        );
        assert_eq!(
            DisplaySession::from(SessionEnv {
                wayland_display: Some("wayland-0"),
                display: Some(":0"),
            }),
            DisplaySession::WaylandWithX11
        );
        assert_eq!(
            DisplaySession::from(SessionEnv {
                wayland_display: Some("   "),
                display: Some(":1"),
            }),
            DisplaySession::X11
        );
        assert_eq!(
            DisplaySession::from(SessionEnv {
                wayland_display: Some(""),
                display: Some(""),
            }),
            DisplaySession::Headless
        );
    }

    #[test]
    fn wayland_plan_selects_wl_clipboard_with_mime_flags() {
        let env = SessionEnv {
            wayland_display: Some("wayland-0"),
            display: None,
        };
        let write_text = CommandPlan::from_env(env, all_tools(), ClipboardOperation::WriteText);
        assert_eq!(write_text.session, DisplaySession::Wayland);
        assert_eq!(write_text.diagnostic, None);
        assert_eq!(
            write_text.commands,
            vec![CommandSpec::new(
                ClipboardTool::WlClipboard,
                "wl-copy",
                &["--type", "text/plain;charset=utf-8"],
            )]
        );

        let write_html = CommandPlan::from_env(env, all_tools(), ClipboardOperation::WriteHtml);
        assert_eq!(
            write_html.commands,
            vec![CommandSpec::new(
                ClipboardTool::WlClipboard,
                "wl-copy",
                &["--type", "text/html"],
            )]
        );

        let read_png = CommandPlan::from_env(env, all_tools(), ClipboardOperation::ReadImagePng);
        assert_eq!(
            read_png.commands,
            vec![CommandSpec::new(
                ClipboardTool::WlClipboard,
                "wl-paste",
                &["--type", "image/png"],
            )]
        );

        let list_types = CommandPlan::from_env(env, all_tools(), ClipboardOperation::ListTypes);
        assert_eq!(
            list_types.commands,
            vec![CommandSpec::new(
                ClipboardTool::WlClipboard,
                "wl-paste",
                &["--list-types"],
            )]
        );
    }

    #[test]
    fn dual_wayland_and_x11_prefers_wayland_then_xclip_then_xsel() {
        let env = SessionEnv {
            wayland_display: Some("wayland-1"),
            display: Some(":0"),
        };
        let read_text = CommandPlan::from_env(env, all_tools(), ClipboardOperation::ReadText);
        assert_eq!(read_text.session, DisplaySession::WaylandWithX11);
        assert_eq!(read_text.diagnostic, None);
        let tools: Vec<ClipboardTool> = read_text.commands.iter().map(|c| c.tool).collect();
        assert_eq!(
            tools,
            vec![
                ClipboardTool::WlClipboard,
                ClipboardTool::WlClipboard,
                ClipboardTool::Xclip,
                ClipboardTool::Xclip,
                ClipboardTool::Xsel,
            ]
        );

        let x11_only_tools = AvailableTools {
            wl_copy: false,
            wl_paste: false,
            xclip: true,
            xsel: true,
        };
        let fallback_html =
            CommandPlan::from_env(env, x11_only_tools, ClipboardOperation::ReadHtml);
        assert_eq!(
            fallback_html.commands,
            vec![CommandSpec::new(
                ClipboardTool::Xclip,
                "xclip",
                &["-selection", "clipboard", "-target", "text/html", "-out"],
            )]
        );
    }

    #[test]
    fn x11_uses_xclip_before_xsel_and_skips_xsel_for_mime_operations() {
        let env = SessionEnv {
            wayland_display: None,
            display: Some(":0"),
        };
        let xsel_only = AvailableTools {
            wl_copy: false,
            wl_paste: false,
            xclip: false,
            xsel: true,
        };
        let text_write = CommandPlan::from_env(env, xsel_only, ClipboardOperation::WriteText);
        assert_eq!(
            text_write.commands,
            vec![CommandSpec::new(
                ClipboardTool::Xsel,
                "xsel",
                &["--clipboard", "--input"],
            )]
        );

        let png_read = CommandPlan::from_env(env, xsel_only, ClipboardOperation::ReadImagePng);
        assert!(png_read.commands.is_empty());
        assert!(
            png_read
                .diagnostic
                .is_some_and(|message| message.contains("xclip") && message.contains("xsel"))
        );

        let uri_read = CommandPlan::from_env(env, all_tools(), ClipboardOperation::ReadUriList);
        assert_eq!(
            uri_read.commands,
            vec![CommandSpec::new(
                ClipboardTool::Xclip,
                "xclip",
                &[
                    "-selection",
                    "clipboard",
                    "-target",
                    "text/uri-list",
                    "-out"
                ],
            )]
        );
    }

    #[test]
    fn headless_and_missing_tools_emit_diagnostics() {
        let headless = CommandPlan::from_env(
            SessionEnv::default(),
            all_tools(),
            ClipboardOperation::WriteText,
        );
        assert_eq!(headless.session, DisplaySession::Headless);
        assert!(headless.commands.is_empty());
        assert!(
            headless
                .diagnostic
                .is_some_and(|message| message.contains("WAYLAND_DISPLAY"))
        );

        let wayland_no_tools = CommandPlan::from_env(
            SessionEnv {
                wayland_display: Some("wayland-0"),
                display: None,
            },
            AvailableTools::default(),
            ClipboardOperation::WriteText,
        );
        assert!(wayland_no_tools.commands.is_empty());
        assert!(
            wayland_no_tools
                .diagnostic
                .is_some_and(|message| message.contains("wl-clipboard"))
        );
    }

    #[test]
    fn mime_offerings_and_uri_list_decode_image_paths() {
        let offerings =
            MimeOfferings::from(b"TARGETS\ntext/plain;charset=utf-8\nIMAGE/PNG\n".to_vec());
        assert!(offerings.has_mime("image/png"));
        assert!(!offerings.has_mime("text/html"));

        let uri_list = "# comment\r\nfile:///tmp/readme.txt\r\nfile://localhost/tmp/My%20Shot%20%E2%9C%93.PNG\r\n";
        assert_eq!(
            UriListImagePath::try_from(uri_list),
            Ok(UriListImagePath("/tmp/My Shot \u{2713}.PNG".to_owned()))
        );
        assert!(UriListImagePath::try_from("https://example.com/a.png\n").is_err());
    }
}
