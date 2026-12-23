use std::fmt::{self, Display, Formatter, Write};

use serde::{Deserialize, Serialize};

use crate::AutostartConfig;

const WINDOWS_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const MAX_APP_ID_LEN: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum CodecError {
    #[error("autostart app_id must not be empty")]
    EmptyAppId,
    #[error("autostart app_id exceeds maximum length of {max} bytes")]
    AppIdTooLong { max: usize },
    #[error("autostart app_id must not contain path traversal segments")]
    AppIdPathTraversal,
    #[error("autostart app_id may only contain ASCII letters, digits, '.', '-', and '_'")]
    InvalidAppIdCharacters,
    #[error("autostart executable path must not be empty")]
    EmptyExecutable,
    #[error("autostart executable path must be valid UTF-8")]
    NonUtf8Executable,
    #[error("autostart executable path must not contain NUL bytes")]
    ExecutableContainsNul,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchAgentFileName(pub String);

impl TryFrom<&AutostartConfig> for LaunchAgentFileName {
    type Error = CodecError;

    fn try_from(config: &AutostartConfig) -> Result<Self, Self::Error> {
        let id = ValidatedAppId::try_from(config.app_id.as_str())?;
        Ok(Self(format!("{}.plist", id.0)))
    }
}

impl AsRef<str> for LaunchAgentFileName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Display for LaunchAgentFileName {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchAgentPlist(pub String);

impl TryFrom<&AutostartConfig> for LaunchAgentPlist {
    type Error = CodecError;

    fn try_from(config: &AutostartConfig) -> Result<Self, Self::Error> {
        let id = ValidatedAppId::try_from(config.app_id.as_str())?;
        let executable = ValidatedExecutable::try_from(config)?;
        let mut xml = String::new();
        let _ = writeln!(xml, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
        let _ = writeln!(
            xml,
            "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">"
        );
        let _ = writeln!(xml, "<plist version=\"1.0\">");
        let _ = writeln!(xml, "<dict>");
        let _ = writeln!(xml, "\t<key>Label</key>");
        let _ = writeln!(xml, "\t<string>{}</string>", String::from(XmlEscaped(id.0)));
        let _ = writeln!(xml, "\t<key>ProgramArguments</key>");
        let _ = writeln!(xml, "\t<array>");
        let _ = writeln!(
            xml,
            "\t\t<string>{}</string>",
            String::from(XmlEscaped(executable.0))
        );
        for arg in &config.args {
            let _ = writeln!(
                xml,
                "\t\t<string>{}</string>",
                String::from(XmlEscaped(arg))
            );
        }
        let _ = writeln!(xml, "\t</array>");
        let _ = writeln!(xml, "\t<key>RunAtLoad</key>");
        let _ = writeln!(xml, "\t<true/>");
        if config.hidden {
            let _ = writeln!(xml, "\t<key>ProcessType</key>");
            let _ = writeln!(xml, "\t<string>Background</string>");
        }
        let _ = writeln!(xml, "</dict>");
        let _ = writeln!(xml, "</plist>");
        Ok(Self(xml))
    }
}

impl AsRef<str> for LaunchAgentPlist {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Display for LaunchAgentPlist {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopFileName(pub String);

impl TryFrom<&AutostartConfig> for DesktopFileName {
    type Error = CodecError;

    fn try_from(config: &AutostartConfig) -> Result<Self, Self::Error> {
        let id = ValidatedAppId::try_from(config.app_id.as_str())?;
        Ok(Self(format!("{}.desktop", id.0)))
    }
}

impl AsRef<str> for DesktopFileName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Display for DesktopFileName {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopEntry(pub String);

impl TryFrom<&AutostartConfig> for DesktopEntry {
    type Error = CodecError;

    fn try_from(config: &AutostartConfig) -> Result<Self, Self::Error> {
        let id = ValidatedAppId::try_from(config.app_id.as_str())?;
        let executable = ValidatedExecutable::try_from(config)?;
        let display_name = if config.display_name.trim().is_empty() {
            id.0
        } else {
            config.display_name.as_str()
        };
        let mut desktop = String::new();
        let _ = writeln!(desktop, "[Desktop Entry]");
        let _ = writeln!(desktop, "Type=Application");
        let _ = writeln!(desktop, "Version=1.0");
        let _ = writeln!(
            desktop,
            "Name={}",
            String::from(DesktopString(display_name))
        );
        let _ = write!(
            desktop,
            "Exec={}",
            String::from(DesktopExecArg(executable.0))
        );
        for arg in &config.args {
            let _ = write!(desktop, " {}", String::from(DesktopExecArg(arg)));
        }
        let _ = writeln!(desktop);
        let _ = writeln!(desktop, "Terminal=false");
        let _ = writeln!(desktop, "X-GNOME-Autostart-enabled=true");
        if config.hidden {
            let _ = writeln!(desktop, "NoDisplay=true");
        }
        Ok(Self(desktop))
    }
}

impl AsRef<str> for DesktopEntry {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Display for DesktopEntry {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsRunEntry {
    pub key_path: String,
    pub value_name: String,
    pub command: String,
}

impl TryFrom<&AutostartConfig> for WindowsRunEntry {
    type Error = CodecError;

    fn try_from(config: &AutostartConfig) -> Result<Self, Self::Error> {
        let id = ValidatedAppId::try_from(config.app_id.as_str())?;
        let executable = ValidatedExecutable::try_from(config)?;
        let mut command = String::from(WindowsCmdArg(executable.0));
        for arg in &config.args {
            command.push(' ');
            command.push_str(&String::from(WindowsCmdArg(arg)));
        }
        Ok(Self {
            key_path: WINDOWS_RUN_KEY.to_string(),
            value_name: id.0.to_string(),
            command,
        })
    }
}

#[derive(Clone, Copy)]
struct ValidatedAppId<'a>(&'a str);

impl<'a> TryFrom<&'a str> for ValidatedAppId<'a> {
    type Error = CodecError;

    fn try_from(raw: &'a str) -> Result<Self, Self::Error> {
        if raw.is_empty() {
            return Err(CodecError::EmptyAppId);
        }
        if raw.len() > MAX_APP_ID_LEN {
            return Err(CodecError::AppIdTooLong {
                max: MAX_APP_ID_LEN,
            });
        }
        if raw == "." || raw == ".." || raw.contains("..") {
            return Err(CodecError::AppIdPathTraversal);
        }
        if !raw
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
        {
            return Err(CodecError::InvalidAppIdCharacters);
        }
        Ok(Self(raw))
    }
}

#[derive(Clone, Copy)]
struct ValidatedExecutable<'a>(&'a str);

impl<'a> TryFrom<&'a AutostartConfig> for ValidatedExecutable<'a> {
    type Error = CodecError;

    fn try_from(config: &'a AutostartConfig) -> Result<Self, Self::Error> {
        if config.executable.as_os_str().is_empty() {
            return Err(CodecError::EmptyExecutable);
        }
        let Some(text) = config.executable.to_str() else {
            return Err(CodecError::NonUtf8Executable);
        };
        if text.contains('\0') {
            return Err(CodecError::ExecutableContainsNul);
        }
        Ok(Self(text))
    }
}

#[derive(Clone, Copy)]
struct XmlEscaped<'a>(&'a str);

impl From<XmlEscaped<'_>> for String {
    fn from(value: XmlEscaped<'_>) -> Self {
        let mut out = String::with_capacity(value.0.len());
        for ch in value.0.chars() {
            match ch {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&apos;"),
                other => out.push(other),
            }
        }
        out
    }
}

#[derive(Clone, Copy)]
struct DesktopString<'a>(&'a str);

impl From<DesktopString<'_>> for String {
    fn from(value: DesktopString<'_>) -> Self {
        let mut out = String::with_capacity(value.0.len());
        for ch in value.0.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                other => out.push(other),
            }
        }
        out
    }
}

#[derive(Clone, Copy)]
struct DesktopExecArg<'a>(&'a str);

impl From<DesktopExecArg<'_>> for String {
    fn from(value: DesktopExecArg<'_>) -> Self {
        let needs_quotes = value.0.is_empty()
            || value.0.chars().any(|ch| {
                matches!(
                    ch,
                    ' ' | '\t'
                        | '\n'
                        | '\r'
                        | '"'
                        | '\''
                        | '\\'
                        | '>'
                        | '<'
                        | '~'
                        | '|'
                        | '&'
                        | ';'
                        | '$'
                        | '*'
                        | '?'
                        | '#'
                        | '('
                        | ')'
                        | '`'
                )
            });
        let mut out = String::with_capacity(value.0.len() + 2);
        if needs_quotes {
            out.push('"');
        }
        for ch in value.0.chars() {
            match ch {
                '%' => out.push_str("%%"),
                '\\' if needs_quotes => out.push_str("\\\\"),
                '"' if needs_quotes => out.push_str("\\\""),
                '`' if needs_quotes => out.push_str("\\`"),
                '$' if needs_quotes => out.push_str("\\$"),
                '\n' if needs_quotes => out.push_str("\\n"),
                '\r' if needs_quotes => out.push_str("\\r"),
                '\t' if needs_quotes => out.push_str("\\t"),
                other => out.push(other),
            }
        }
        if needs_quotes {
            out.push('"');
        }
        out
    }
}

#[derive(Clone, Copy)]
struct WindowsCmdArg<'a>(&'a str);

impl From<WindowsCmdArg<'_>> for String {
    fn from(value: WindowsCmdArg<'_>) -> Self {
        let needs_quotes = value.0.is_empty()
            || value
                .0
                .chars()
                .any(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r' | '"'));
        if !needs_quotes {
            return value.0.to_string();
        }
        let mut out = String::with_capacity(value.0.len() + 2);
        out.push('"');
        let mut backslashes = 0usize;
        for ch in value.0.chars() {
            if ch == '\\' {
                backslashes += 1;
                continue;
            }
            if ch == '"' {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
                continue;
            }
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            out.push(ch);
        }
        for _ in 0..(backslashes * 2) {
            out.push('\\');
        }
        out.push('"');
        out
    }
}
