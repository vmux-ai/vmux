#[cfg(target_os = "linux")]
use std::{
    env,
    ffi::OsStr,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[cfg(target_os = "linux")]
use tracing::{debug, warn};

#[cfg(target_os = "linux")]
use super::{
    ClipboardHasImage, ClipboardHtmlRead, ClipboardHtmlWrite, ClipboardImageFilePath,
    ClipboardImagePng, ClipboardQuery, ClipboardTextRead, ClipboardTextWrite,
};
#[cfg(any(target_os = "linux", test))]
use mime::{MimeOfferings, UriListImagePath};
use plan::{AvailableTools, ClipboardOperation, CommandPlan, SessionEnv};
#[cfg(test)]
use plan::{ClipboardTool, CommandSpec, DisplaySession};

mod mime;
mod plan;

#[cfg(target_os = "linux")]
impl From<Option<&OsStr>> for AvailableTools {
    fn from(path: Option<&OsStr>) -> Self {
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

#[cfg(target_os = "linux")]
impl From<ClipboardOperation> for CommandPlan {
    fn from(operation: ClipboardOperation) -> Self {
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
        Self::from((
            SessionEnv {
                wayland_display: wayland.as_deref(),
                display: display.as_deref(),
            },
            AvailableTools::from(path.as_deref()),
            operation,
        ))
    }
}

#[cfg(target_os = "linux")]
impl From<(&CommandPlan, &[u8])> for ClipboardTextWrite {
    fn from((plan, bytes): (&CommandPlan, &[u8])) -> Self {
        if let Some(diagnostic) = plan.diagnostic {
            warn!(session = ?plan.session, "{diagnostic}");
            return Self(false);
        }
        for spec in &plan.commands {
            let spawn = |program: &Path| {
                Command::new(program)
                    .args(spec.args)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
            };
            let spawned = spawn(Path::new(spec.program)).or_else(|error| {
                if error.kind() == ErrorKind::NotFound {
                    spawn(&Path::new("/usr/bin").join(spec.program))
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
                        continue;
                    }
                    if child.wait().is_ok_and(|status| status.success()) {
                        return Self(true);
                    }
                    warn!(
                        tool = ?spec.tool,
                        program = spec.program,
                        "clipboard helper exited with non-zero status"
                    );
                }
                Err(error) => {
                    warn!(
                        tool = ?spec.tool,
                        program = spec.program,
                        "clipboard helper failed to spawn: {error}"
                    );
                }
            }
        }
        Self(false)
    }
}

#[cfg(target_os = "linux")]
impl From<&str> for ClipboardTextWrite {
    fn from(text: &str) -> Self {
        let plan = CommandPlan::from(ClipboardOperation::WriteText);
        Self::from((&plan, text.as_bytes()))
    }
}

#[cfg(target_os = "linux")]
impl From<ClipboardQuery> for ClipboardTextRead {
    fn from(_: ClipboardQuery) -> Self {
        let plan = CommandPlan::from(ClipboardOperation::ReadText);
        if let Some(diagnostic) = plan.diagnostic {
            debug!(session = ?plan.session, "{diagnostic}");
            return Self(None);
        }
        for spec in &plan.commands {
            let run = |program: &Path| {
                Command::new(program)
                    .args(spec.args)
                    .stdin(Stdio::null())
                    .output()
            };
            let Ok(output) = run(Path::new(spec.program)).or_else(|error| {
                if error.kind() == ErrorKind::NotFound {
                    run(&Path::new("/usr/bin").join(spec.program))
                } else {
                    Err(error)
                }
            }) else {
                continue;
            };
            if output.status.success() {
                return Self(Some(String::from_utf8_lossy(&output.stdout).into_owned()));
            }
            debug!(
                tool = ?spec.tool,
                program = spec.program,
                "clipboard helper read exited with non-zero status"
            );
        }
        Self(None)
    }
}

#[cfg(target_os = "linux")]
impl From<&str> for ClipboardHtmlWrite {
    fn from(html: &str) -> Self {
        let plan = CommandPlan::from(ClipboardOperation::WriteHtml);
        Self(ClipboardTextWrite::from((&plan, html.as_bytes())).0)
    }
}

#[cfg(target_os = "linux")]
impl From<ClipboardQuery> for ClipboardHtmlRead {
    fn from(_: ClipboardQuery) -> Self {
        let plan = CommandPlan::from(ClipboardOperation::ReadHtml);
        if let Some(diagnostic) = plan.diagnostic {
            debug!(session = ?plan.session, "{diagnostic}");
            return Self(None);
        }
        for spec in &plan.commands {
            let run = |program: &Path| {
                Command::new(program)
                    .args(spec.args)
                    .stdin(Stdio::null())
                    .output()
            };
            let Ok(output) = run(Path::new(spec.program)).or_else(|error| {
                if error.kind() == ErrorKind::NotFound {
                    run(&Path::new("/usr/bin").join(spec.program))
                } else {
                    Err(error)
                }
            }) else {
                continue;
            };
            if output.status.success() {
                return Self(Some(String::from_utf8_lossy(&output.stdout).into_owned()));
            }
            debug!(
                tool = ?spec.tool,
                program = spec.program,
                "clipboard helper read exited with non-zero status"
            );
        }
        Self(None)
    }
}

#[cfg(target_os = "linux")]
impl From<ClipboardQuery> for ClipboardHasImage {
    fn from(_: ClipboardQuery) -> Self {
        let plan = CommandPlan::from(ClipboardOperation::ListTypes);
        if let Some(diagnostic) = plan.diagnostic {
            debug!(session = ?plan.session, "{diagnostic}");
            return Self(false);
        }
        for spec in &plan.commands {
            let run = |program: &Path| {
                Command::new(program)
                    .args(spec.args)
                    .stdin(Stdio::null())
                    .output()
            };
            let Ok(output) = run(Path::new(spec.program)).or_else(|error| {
                if error.kind() == ErrorKind::NotFound {
                    run(&Path::new("/usr/bin").join(spec.program))
                } else {
                    Err(error)
                }
            }) else {
                continue;
            };
            if output.status.success() {
                let offerings = MimeOfferings::from(output.stdout);
                return Self(
                    offerings
                        .0
                        .lines()
                        .map(str::trim)
                        .any(|line| line.eq_ignore_ascii_case("image/png")),
                );
            }
            debug!(
                tool = ?spec.tool,
                program = spec.program,
                "clipboard helper read exited with non-zero status"
            );
        }
        Self(false)
    }
}

#[cfg(target_os = "linux")]
impl From<ClipboardQuery> for ClipboardImagePng {
    fn from(_: ClipboardQuery) -> Self {
        let plan = CommandPlan::from(ClipboardOperation::ReadImagePng);
        if let Some(diagnostic) = plan.diagnostic {
            debug!(session = ?plan.session, "{diagnostic}");
            return Self(None);
        }
        for spec in &plan.commands {
            let run = |program: &Path| {
                Command::new(program)
                    .args(spec.args)
                    .stdin(Stdio::null())
                    .output()
            };
            let Ok(output) = run(Path::new(spec.program)).or_else(|error| {
                if error.kind() == ErrorKind::NotFound {
                    run(&Path::new("/usr/bin").join(spec.program))
                } else {
                    Err(error)
                }
            }) else {
                continue;
            };
            if output.status.success() {
                return Self((!output.stdout.is_empty()).then_some(output.stdout));
            }
            debug!(
                tool = ?spec.tool,
                program = spec.program,
                "clipboard helper read exited with non-zero status"
            );
        }
        Self(None)
    }
}

#[cfg(target_os = "linux")]
impl From<ClipboardQuery> for ClipboardImageFilePath {
    fn from(_: ClipboardQuery) -> Self {
        let plan = CommandPlan::from(ClipboardOperation::ReadUriList);
        if let Some(diagnostic) = plan.diagnostic {
            debug!(session = ?plan.session, "{diagnostic}");
            return Self(None);
        }
        for spec in &plan.commands {
            let run = |program: &Path| {
                Command::new(program)
                    .args(spec.args)
                    .stdin(Stdio::null())
                    .output()
            };
            let Ok(output) = run(Path::new(spec.program)).or_else(|error| {
                if error.kind() == ErrorKind::NotFound {
                    run(&Path::new("/usr/bin").join(spec.program))
                } else {
                    Err(error)
                }
            }) else {
                continue;
            };
            if output.status.success() {
                return Self(
                    UriListImagePath::try_from(String::from_utf8_lossy(&output.stdout).as_ref())
                        .ok()
                        .map(|path| path.0),
                );
            }
            debug!(
                tool = ?spec.tool,
                program = spec.program,
                "clipboard helper read exited with non-zero status"
            );
        }
        Self(None)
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
        let write_text = CommandPlan::from((env, all_tools(), ClipboardOperation::WriteText));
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

        let write_html = CommandPlan::from((env, all_tools(), ClipboardOperation::WriteHtml));
        assert_eq!(
            write_html.commands,
            vec![CommandSpec::new(
                ClipboardTool::WlClipboard,
                "wl-copy",
                &["--type", "text/html"],
            )]
        );

        let read_png = CommandPlan::from((env, all_tools(), ClipboardOperation::ReadImagePng));
        assert_eq!(
            read_png.commands,
            vec![CommandSpec::new(
                ClipboardTool::WlClipboard,
                "wl-paste",
                &["--type", "image/png"],
            )]
        );

        let list_types = CommandPlan::from((env, all_tools(), ClipboardOperation::ListTypes));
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
        let read_text = CommandPlan::from((env, all_tools(), ClipboardOperation::ReadText));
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
        let fallback_html = CommandPlan::from((env, x11_only_tools, ClipboardOperation::ReadHtml));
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
        let text_write = CommandPlan::from((env, xsel_only, ClipboardOperation::WriteText));
        assert_eq!(
            text_write.commands,
            vec![CommandSpec::new(
                ClipboardTool::Xsel,
                "xsel",
                &["--clipboard", "--input"],
            )]
        );

        let png_read = CommandPlan::from((env, xsel_only, ClipboardOperation::ReadImagePng));
        assert!(png_read.commands.is_empty());
        assert!(
            png_read
                .diagnostic
                .is_some_and(|message| message.contains("xclip") && message.contains("xsel"))
        );

        let uri_read = CommandPlan::from((env, all_tools(), ClipboardOperation::ReadUriList));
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
        let headless = CommandPlan::from((
            SessionEnv::default(),
            all_tools(),
            ClipboardOperation::WriteText,
        ));
        assert_eq!(headless.session, DisplaySession::Headless);
        assert!(headless.commands.is_empty());
        assert!(
            headless
                .diagnostic
                .is_some_and(|message| message.contains("WAYLAND_DISPLAY"))
        );

        let wayland_no_tools = CommandPlan::from((
            SessionEnv {
                wayland_display: Some("wayland-0"),
                display: None,
            },
            AvailableTools::default(),
            ClipboardOperation::WriteText,
        ));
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
        assert!(
            offerings
                .0
                .lines()
                .map(str::trim)
                .any(|line| line.eq_ignore_ascii_case("image/png"))
        );
        assert!(
            !offerings
                .0
                .lines()
                .map(str::trim)
                .any(|line| line.eq_ignore_ascii_case("text/html"))
        );

        let uri_list = "# comment\r\nfile:///tmp/readme.txt\r\nfile://localhost/tmp/My%20Shot%20%E2%9C%93.PNG\r\n";
        assert_eq!(
            UriListImagePath::try_from(uri_list),
            Ok(UriListImagePath("/tmp/My Shot \u{2713}.PNG".to_owned()))
        );
        assert!(UriListImagePath::try_from("https://example.com/a.png\n").is_err());
    }
}
