use std::io::{self, BufRead, IsTerminal, Write};

use vmux_manifest::cli::CliArgumentManifest;

use crate::platform::InteractiveSelection;

#[derive(Clone, Copy)]
pub(super) struct TerminalPrompt {
    pub(super) interactive: bool,
}

impl Default for TerminalPrompt {
    fn default() -> Self {
        Self {
            interactive: io::stdin().is_terminal() && io::stderr().is_terminal(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct TerminalArgPrompt<'a>(
    pub(super) TerminalPrompt,
    pub(super) &'a CliArgumentManifest,
);

impl TryFrom<TerminalArgPrompt<'_>> for String {
    type Error = String;

    fn try_from(
        TerminalArgPrompt(prompt, arg): TerminalArgPrompt<'_>,
    ) -> Result<Self, Self::Error> {
        if prompt.interactive && !arg.values.is_empty() {
            let label = String::from(PromptLabel(arg));
            if let Some(result) =
                InteractiveSelection::from((label.as_str(), arg.values.as_slice())).0
            {
                return result;
            }
        }
        let mut stdin = io::stdin().lock();
        let mut stderr = io::stderr().lock();
        String::try_from(CliPrompt {
            input: &mut stdin,
            output: &mut stderr,
            arg,
        })
    }
}

pub(super) struct CliPrompt<'a> {
    input: &'a mut dyn BufRead,
    output: &'a mut dyn Write,
    arg: &'a CliArgumentManifest,
}

impl TryFrom<CliPrompt<'_>> for String {
    type Error = String;

    fn try_from(prompt: CliPrompt<'_>) -> Result<Self, Self::Error> {
        let label = String::from(PromptLabel(prompt.arg));
        if !prompt.arg.values.is_empty() {
            let values = &prompt.arg.values;
            writeln!(prompt.output, "? {label}:").map_err(|e| e.to_string())?;
            for (idx, value) in values.iter().enumerate() {
                writeln!(prompt.output, "  {}) {value}", idx + 1).map_err(|e| e.to_string())?;
            }
            loop {
                write!(
                    prompt.output,
                    "  Select [1-{} or name, default=1]: ",
                    values.len()
                )
                .map_err(|e| e.to_string())?;
                prompt.output.flush().map_err(|e| e.to_string())?;
                let mut line = String::new();
                let read = prompt
                    .input
                    .read_line(&mut line)
                    .map_err(|e| e.to_string())?;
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
                    prompt.output,
                    "  Invalid selection '{trimmed}'; choose 1-{} or one of: {}",
                    values.len(),
                    values.join(", ")
                )
                .map_err(|e| e.to_string())?;
            }
        }
        loop {
            write!(prompt.output, "? {label}: ").map_err(|e| e.to_string())?;
            prompt.output.flush().map_err(|e| e.to_string())?;
            let mut line = String::new();
            let read = prompt
                .input
                .read_line(&mut line)
                .map_err(|e| e.to_string())?;
            if read == 0 {
                return Err("prompt canceled".into());
            }
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
            writeln!(prompt.output, "  Value is required.").map_err(|e| e.to_string())?;
        }
    }
}

struct PromptLabel<'a>(&'a CliArgumentManifest);

impl From<PromptLabel<'_>> for String {
    fn from(label: PromptLabel<'_>) -> Self {
        let name = if let Some(long) = &label.0.long {
            format!("--{long}")
        } else if let Some(value_name) = &label.0.value_name {
            value_name.clone()
        } else {
            label.0.id.clone()
        };
        match &label.0.help {
            Some(help) if !help.is_empty() => format!("{name} ({help})"),
            _ => name,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use vmux_manifest::cli::{CliArgTransform, CliArgType};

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
            arg_type: CliArgType::String,
            tool_arg: None,
            transform: CliArgTransform::None,
        }
    }

    #[test]
    fn numbered_selector_accepts_index_name_and_default_first_choice() {
        let arg = sample_platform_arg();

        let mut out = Vec::new();
        let mut input = Cursor::new(b"3\n");
        let picked = String::try_from(CliPrompt {
            input: &mut input,
            output: &mut out,
            arg: &arg,
        })
        .unwrap();
        assert_eq!(picked, "macos");

        let mut out2 = Vec::new();
        let mut input2 = Cursor::new(b"web\n");
        let picked2 = String::try_from(CliPrompt {
            input: &mut input2,
            output: &mut out2,
            arg: &arg,
        })
        .unwrap();
        assert_eq!(picked2, "web");

        let mut out3 = Vec::new();
        let mut input3 = Cursor::new(b"\n");
        let picked3 = String::try_from(CliPrompt {
            input: &mut input3,
            output: &mut out3,
            arg: &arg,
        })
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
        let entered = String::try_from(CliPrompt {
            input: &mut input,
            output: &mut out,
            arg: &arg,
        })
        .unwrap();
        assert_eq!(entered, "my_app");

        let mut out_cancel = Vec::new();
        let mut eof = Cursor::new(b"");
        let err = String::try_from(CliPrompt {
            input: &mut eof,
            output: &mut out_cancel,
            arg: &arg,
        })
        .unwrap_err();
        assert!(err.contains("canceled"));
    }
}
