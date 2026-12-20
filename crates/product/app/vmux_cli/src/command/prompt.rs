use std::io::{self, BufRead, IsTerminal, Write};
#[cfg(all(unix, feature = "runtime"))]
use std::os::unix::io::AsRawFd;

use vmux_feature::cli::CliArgumentManifest;
#[cfg(all(unix, feature = "runtime"))]
use vmux_tui_dom::theme::{Rgb, Theme, ThemeStore};

pub(super) struct TerminalPrompt {
    interactive: bool,
}

impl TerminalPrompt {
    pub(super) fn detect() -> Self {
        Self {
            interactive: io::stdin().is_terminal() && io::stderr().is_terminal(),
        }
    }

    pub(super) fn is_interactive(&self) -> bool {
        self.interactive
    }

    pub(super) fn prompt_argument(&self, arg: &CliArgumentManifest) -> Result<String, String> {
        #[cfg(all(unix, feature = "runtime"))]
        if self.interactive && !arg.values.is_empty() {
            let label = PromptLabel(arg).format();
            if let Ok(result) = RawSelector::new(&label, &arg.values).run() {
                return result;
            }
        }
        let mut stdin = io::stdin().lock();
        let mut stderr = io::stderr().lock();
        CliPrompt::new(&mut stdin, &mut stderr).prompt_missing(arg)
    }
}

pub(super) struct CliPrompt<'a> {
    input: &'a mut dyn BufRead,
    output: &'a mut dyn Write,
}

impl<'a> CliPrompt<'a> {
    pub(super) fn new(input: &'a mut dyn BufRead, output: &'a mut dyn Write) -> Self {
        Self { input, output }
    }

    pub(super) fn prompt_missing(&mut self, arg: &CliArgumentManifest) -> Result<String, String> {
        let label = PromptLabel(arg).format();
        if !arg.values.is_empty() {
            return self.select_numbered(&label, &arg.values);
        }
        self.prompt_text(&label)
    }

    fn select_numbered(&mut self, label: &str, values: &[String]) -> Result<String, String> {
        writeln!(self.output, "? {label}:").map_err(|e| e.to_string())?;
        for (idx, value) in values.iter().enumerate() {
            writeln!(self.output, "  {}) {value}", idx + 1).map_err(|e| e.to_string())?;
        }
        loop {
            write!(
                self.output,
                "  Select [1-{} or name, default=1]: ",
                values.len()
            )
            .map_err(|e| e.to_string())?;
            self.output.flush().map_err(|e| e.to_string())?;
            let mut line = String::new();
            let read = self.input.read_line(&mut line).map_err(|e| e.to_string())?;
            if read == 0 {
                return Err("prompt canceled".into());
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return Ok(values[0].clone());
            }
            if let Ok(num) = trimmed.parse::<usize>()
                && (1..=values.len()).contains(&num)
            {
                return Ok(values[num - 1].clone());
            }
            if let Some(found) = values.iter().find(|v| v.eq_ignore_ascii_case(trimmed)) {
                return Ok(found.clone());
            }
            writeln!(
                self.output,
                "  Invalid selection '{trimmed}'; choose 1-{} or one of: {}",
                values.len(),
                values.join(", ")
            )
            .map_err(|e| e.to_string())?;
        }
    }

    fn prompt_text(&mut self, label: &str) -> Result<String, String> {
        loop {
            write!(self.output, "? {label}: ").map_err(|e| e.to_string())?;
            self.output.flush().map_err(|e| e.to_string())?;
            let mut line = String::new();
            let read = self.input.read_line(&mut line).map_err(|e| e.to_string())?;
            if read == 0 {
                return Err("prompt canceled".into());
            }
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
            writeln!(self.output, "  Value is required.").map_err(|e| e.to_string())?;
        }
    }
}

struct PromptLabel<'a>(&'a CliArgumentManifest);

impl PromptLabel<'_> {
    fn format(&self) -> String {
        let name = if let Some(long) = &self.0.long {
            format!("--{long}")
        } else if let Some(value_name) = &self.0.value_name {
            value_name.clone()
        } else {
            self.0.id.clone()
        };
        match &self.0.help {
            Some(help) if !help.is_empty() => format!("{name} ({help})"),
            _ => name,
        }
    }
}

#[cfg(all(unix, feature = "runtime"))]
struct RawModeGuard {
    fd: libc::c_int,
    original: libc::termios,
}

#[cfg(all(unix, feature = "runtime"))]
impl RawModeGuard {
    fn enter(fd: libc::c_int) -> io::Result<Self> {
        let mut original = std::mem::MaybeUninit::<libc::termios>::uninit();
        let rc = unsafe { libc::tcgetattr(fd, original.as_mut_ptr()) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        let original = unsafe { original.assume_init() };
        let mut raw = original;
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
        raw.c_cc[libc::VMIN] = 1;
        raw.c_cc[libc::VTIME] = 0;
        let rc = unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { fd, original })
    }
}

#[cfg(all(unix, feature = "runtime"))]
impl Drop for RawModeGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::tcsetattr(self.fd, libc::TCSANOW, &self.original);
        }
    }
}

#[cfg(all(unix, feature = "runtime"))]
struct SelectorView<'a> {
    label: &'a str,
    values: &'a [String],
    accent: String,
    primary: String,
    muted: String,
}

#[cfg(all(unix, feature = "runtime"))]
impl<'a> SelectorView<'a> {
    fn new(label: &'a str, values: &'a [String]) -> Self {
        let palette = Theme::new(ThemeStore::load(), false).palette();
        let ansi = |c: Rgb| format!("\x1b[38;2;{};{};{}m", c.0, c.1, c.2);
        Self {
            label,
            values,
            accent: ansi(palette.accent),
            primary: ansi(palette.primary),
            muted: ansi(palette.muted),
        }
    }

    fn header(&self, out: &mut impl Write) -> io::Result<()> {
        writeln!(
            out,
            "{}?\x1b[0m {} {}(↑/↓ to move, Enter to select, Esc to cancel)\x1b[0m",
            self.accent, self.label, self.muted
        )
    }

    fn draw(&self, out: &mut impl Write, selected: usize, rewind: bool) -> io::Result<()> {
        if rewind {
            write!(out, "\x1b[{}A", self.values.len())?;
        }
        for (idx, item) in self.values.iter().enumerate() {
            if idx == selected {
                writeln!(out, "\x1b[2K  {}❯ {item}\x1b[0m", self.primary)?;
            } else {
                writeln!(out, "\x1b[2K    {}{item}\x1b[0m", self.muted)?;
            }
        }
        out.flush()
    }

    fn finish(&self, out: &mut impl Write, chosen: Option<&str>) -> io::Result<()> {
        write!(out, "\x1b[{}A", self.values.len())?;
        for _ in self.values {
            writeln!(out, "\x1b[2K")?;
        }
        write!(out, "\x1b[{}A", self.values.len())?;
        if let Some(chosen) = chosen {
            writeln!(
                out,
                "\x1b[1A\x1b[2K{}✓\x1b[0m {}: {}{chosen}\x1b[0m",
                self.primary, self.label, self.primary
            )?;
        }
        out.flush()
    }
}

#[cfg(all(unix, feature = "runtime"))]
#[derive(Clone, Copy)]
struct EscapeReader(libc::c_int);

#[cfg(all(unix, feature = "runtime"))]
impl EscapeReader {
    fn read_byte(self) -> io::Result<Option<u8>> {
        let mut byte = 0u8;
        loop {
            let rc = unsafe { libc::read(self.0, (&raw mut byte).cast::<libc::c_void>(), 1) };
            if rc == 1 {
                return Ok(Some(byte));
            }
            if rc == 0 {
                return Ok(None);
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                return Err(err);
            }
        }
    }

    fn poll_readable(self, timeout_ms: libc::c_int) -> bool {
        let mut pfd = libc::pollfd {
            fd: self.0,
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        rc > 0 && (pfd.revents & (libc::POLLIN | libc::POLLHUP)) != 0
    }

    fn read_escape(self) -> Option<i8> {
        if !self.poll_readable(35) {
            return None;
        }
        let prefix = self.read_byte().ok()??;
        if !matches!(prefix, b'[' | b'O') {
            return Some(0);
        }
        let mut seq = Vec::with_capacity(8);
        for _ in 0..16 {
            if !self.poll_readable(15) {
                break;
            }
            let Some(byte) = self.read_byte().ok()? else {
                break;
            };
            seq.push(byte);
            if (0x40..=0x7e).contains(&byte) {
                break;
            }
        }
        match seq.as_slice() {
            [b'A'] => Some(-1),
            [b'B'] => Some(1),
            _ => Some(0),
        }
    }
}

#[cfg(all(unix, feature = "runtime"))]
struct RawSelector<'a> {
    view: SelectorView<'a>,
}

#[cfg(all(unix, feature = "runtime"))]
impl<'a> RawSelector<'a> {
    fn new(label: &'a str, values: &'a [String]) -> Self {
        Self {
            view: SelectorView::new(label, values),
        }
    }

    fn run(&self) -> io::Result<Result<String, String>> {
        let stdin = io::stdin();
        let fd = stdin.as_raw_fd();
        let mut stderr = io::stderr().lock();
        let _guard = RawModeGuard::enter(fd)?;
        let len = self.view.values.len();
        let mut selected = 0usize;
        self.view.header(&mut stderr)?;
        self.view.draw(&mut stderr, selected, false)?;
        let reader = EscapeReader(fd);
        loop {
            let Some(byte) = reader.read_byte()? else {
                return Ok(Err("prompt canceled".into()));
            };
            match byte {
                b'\r' | b'\n' => {
                    let chosen = self.view.values[selected].clone();
                    self.view.finish(&mut stderr, Some(&chosen))?;
                    return Ok(Ok(chosen));
                }
                3 | 4 | b'q' => {
                    self.view.finish(&mut stderr, None)?;
                    return Ok(Err("prompt canceled".into()));
                }
                b'k' => {
                    selected = (selected + len - 1) % len;
                    self.view.draw(&mut stderr, selected, true)?;
                }
                b'j' => {
                    selected = (selected + 1) % len;
                    self.view.draw(&mut stderr, selected, true)?;
                }
                b'1'..=b'9' => {
                    let idx = usize::from(byte - b'1');
                    if idx < len {
                        let chosen = self.view.values[idx].clone();
                        self.view.finish(&mut stderr, Some(&chosen))?;
                        return Ok(Ok(chosen));
                    }
                }
                0x1b => match reader.read_escape() {
                    None => {
                        self.view.finish(&mut stderr, None)?;
                        return Ok(Err("prompt canceled".into()));
                    }
                    Some(-1) => {
                        selected = (selected + len - 1) % len;
                        self.view.draw(&mut stderr, selected, true)?;
                    }
                    Some(1) => {
                        selected = (selected + 1) % len;
                        self.view.draw(&mut stderr, selected, true)?;
                    }
                    Some(_) => {}
                },
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn sample_platform_arg() -> CliArgumentManifest {
        CliArgumentManifest {
            id: "platform".into(),
            long: Some("platform".into()),
            short: Some('P'),
            index: None,
            value_name: Some("PLATFORM".into()),
            required: true,
            flag: false,
            multiple: false,
            trailing: false,
            allow_hyphen_values: false,
            global: false,
            hidden: false,
            default: None,
            values: vec!["desktop".into(), "web".into(), "macos".into()],
            help: Some("Target platform".into()),
            arg_type: vmux_feature::cli::CliArgType::String,
            tool_arg: None,
            transform: vmux_feature::cli::CliArgTransform::None,
        }
    }

    #[test]
    fn numbered_selector_accepts_index_name_and_default_first_choice() {
        let arg = sample_platform_arg();

        let mut out = Vec::new();
        let mut input = Cursor::new(b"3\n");
        let picked = CliPrompt::new(&mut input, &mut out)
            .prompt_missing(&arg)
            .unwrap();
        assert_eq!(picked, "macos");

        let mut out2 = Vec::new();
        let mut input2 = Cursor::new(b"web\n");
        let picked2 = CliPrompt::new(&mut input2, &mut out2)
            .prompt_missing(&arg)
            .unwrap();
        assert_eq!(picked2, "web");

        let mut out3 = Vec::new();
        let mut input3 = Cursor::new(b"\n");
        let picked3 = CliPrompt::new(&mut input3, &mut out3)
            .prompt_missing(&arg)
            .unwrap();
        assert_eq!(picked3, "desktop");
    }

    #[test]
    fn text_prompt_retries_empty_lines_and_handles_cancel() {
        let mut arg = sample_platform_arg();
        arg.id = "name".into();
        arg.long = None;
        arg.value_name = Some("NAME".into());
        arg.values.clear();

        let mut out = Vec::new();
        let mut input = Cursor::new(b"\n   \nmy_app\n");
        let entered = CliPrompt::new(&mut input, &mut out)
            .prompt_missing(&arg)
            .unwrap();
        assert_eq!(entered, "my_app");

        let mut out_cancel = Vec::new();
        let mut eof = Cursor::new(b"");
        let err = CliPrompt::new(&mut eof, &mut out_cancel)
            .prompt_missing(&arg)
            .unwrap_err();
        assert!(err.contains("canceled"));
    }
}
