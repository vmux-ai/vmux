use std::io::{self, BufRead, IsTerminal, Write};

use vmux_feature::cli::CliArgumentManifest;

use crate::platform::InteractiveSelection;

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
        if self.interactive && !arg.values.is_empty() {
            let label = PromptLabel(arg).format();
            if let Some(result) =
                InteractiveSelection::from((label.as_str(), arg.values.as_slice())).0
            {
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
