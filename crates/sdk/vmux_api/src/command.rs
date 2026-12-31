use std::path::{Path, PathBuf};

use args::CommandArgs;
use invocation::ProgramInvocation;

mod args;
mod invocation;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExploreStep {
    Read { path: String },
    Search { query: String, path: String },
    List { path: String },
}

struct UnquotedRedirection<'a>(&'a str);

impl From<UnquotedRedirection<'_>> for bool {
    fn from(input: UnquotedRedirection<'_>) -> Self {
        let mut in_single = false;
        let mut in_double = false;
        let mut escaped = false;
        for ch in input.0.chars() {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' && !in_single {
                escaped = true;
                continue;
            }
            if ch == '\'' && !in_double {
                in_single = !in_single;
                continue;
            }
            if ch == '"' && !in_single {
                in_double = !in_double;
                continue;
            }
            if !in_single && !in_double && matches!(ch, '>' | '<') {
                return true;
            }
        }
        false
    }
}

struct JoinedPath<'a>(&'a str, &'a Path);

impl From<JoinedPath<'_>> for String {
    fn from(input: JoinedPath<'_>) -> Self {
        let dir = input.1.to_string_lossy();
        if dir.is_empty() || input.0.starts_with('/') || Path::new(input.0).is_absolute() {
            return input.0.to_string();
        }
        let bytes = dir.as_bytes();
        let is_windows_dir = dir.starts_with("\\\\")
            || (bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && matches!(bytes[2], b'\\' | b'/'));
        if is_windows_dir {
            let sep = if dir.contains('/') && !dir.contains('\\') {
                '/'
            } else {
                '\\'
            };
            let trimmed = dir.trim_end_matches(['/', '\\']);
            format!("{trimmed}{sep}{}", input.0)
        } else {
            let trimmed = dir.trim_end_matches('/');
            if trimmed.is_empty() {
                format!("/{}", input.0)
            } else {
                format!("{trimmed}/{}", input.0)
            }
        }
    }
}

impl From<Source<'_>> for Option<Vec<ExploreStep>> {
    fn from(source: Source<'_>) -> Self {
        let (mut steps, mut directory) = (Vec::new(), PathBuf::new());
        for command in Vec::<&str>::from(SourceParts(source.0)) {
            <()>::try_from(ParsedCommand {
                command,
                directory: &mut directory,
                steps: &mut steps,
            })
            .ok()?;
        }
        (!steps.is_empty()).then_some(steps)
    }
}

impl From<(ExploreStep, &Path)> for ExploreStep {
    fn from((mut step, directory): (ExploreStep, &Path)) -> Self {
        let path = match &mut step {
            Self::Read { path } | Self::List { path } | Self::Search { path, .. } => path,
        };
        *path = String::from(JoinedPath(path, directory));
        step
    }
}

struct ParsedCommand<'a> {
    command: &'a str,
    directory: &'a mut PathBuf,
    steps: &'a mut Vec<ExploreStep>,
}

impl TryFrom<ParsedCommand<'_>> for () {
    type Error = ();

    fn try_from(input: ParsedCommand<'_>) -> Result<Self, Self::Error> {
        let ParsedCommand {
            command,
            directory,
            steps,
        } = input;
        if command.contains("$(")
            || command.contains('`')
            || bool::from(UnquotedRedirection(command))
        {
            return Err(());
        }
        let words = Vec::<String>::try_from(CommandArgs(command))?;
        let Some(program) = words.first() else {
            return Ok(());
        };
        let program_name = program.rsplit('/').next().unwrap_or(program);
        if matches!(program_name, "bash" | "sh" | "zsh") {
            let argument = words
                .iter()
                .position(|word| matches!(word.as_str(), "-c" | "-lc" | "-ic" | "-lic" | "-ilc"))
                .ok_or(())?;
            let nested =
                Option::<Vec<ExploreStep>>::from(Source(words.get(argument + 1).ok_or(())?))
                    .ok_or(())?;
            for step in nested {
                steps.push(ExploreStep::from((step, directory.as_path())));
            }
            return Ok(());
        }
        if program_name == "cd" {
            let path = words.get(1).ok_or(())?;
            if words.len() != 2 || path == "-" {
                return Err(());
            }
            *directory = PathBuf::from(String::from(JoinedPath(path, directory)));
            return Ok(());
        }
        const FIND_MUT: &[&str] = &[
            "-delete", "-exec", "-execdir", "-ok", "-okdir", "-fls", "-fprint", "-fprint0",
            "-fprintf",
        ];
        let sed_in_place = program.ends_with("sed")
            && words
                .iter()
                .any(|w| w.starts_with("-i") || w.starts_with("--in-place"));
        let find_mut =
            program_name == "find" && words[1..].iter().any(|w| FIND_MUT.contains(&w.as_str()));
        if sed_in_place || find_mut {
            return Err(());
        }
        let parsed = Vec::<ExploreStep>::try_from(ProgramInvocation {
            program: program_name,
            words: &words,
        })?;
        for step in parsed {
            steps.push(ExploreStep::from((step, directory.as_path())));
        }
        Ok(())
    }
}

pub(crate) struct Source<'a>(pub(crate) &'a str);

impl From<Source<'_>> for bool {
    fn from(source: Source<'_>) -> Self {
        ["const ", "let ", "await ", "text(", "//"]
            .iter()
            .any(|prefix| source.0.trim_start().starts_with(prefix))
    }
}

impl From<Source<'_>> for Option<(String, Option<String>)> {
    fn from(source: Source<'_>) -> Self {
        let raw = source.0.trim();
        if raw.is_empty() {
            return None;
        }
        if raw.starts_with('{') {
            let shell = Option::<String>::from(JsObjectProperty(raw, &["shell"]));
            let command =
                Option::<String>::from(JsObjectProperty(raw, &["cmd", "command", "script"]))
                    .unwrap_or_else(|| raw.to_string());
            return Some((command, shell));
        }
        if bool::from(Source(raw)) {
            let (commands, shells, _, _) =
                <(Vec<String>, Vec<Option<String>>, Vec<String>, Vec<String>)>::from(ScriptSource(
                    raw,
                ));
            let shell = shells.first().and_then(Option::as_ref).and_then(|first| {
                shells
                    .iter()
                    .all(|value| value.as_ref() == Some(first))
                    .then(|| first.clone())
            });
            if !commands.is_empty() {
                return Some((commands.join("\n"), shell));
            }
            return Some((raw.to_string(), shell));
        }
        Some((raw.to_string(), None))
    }
}

impl From<Source<'_>> for Vec<String> {
    fn from(source: Source<'_>) -> Self {
        let raw = source.0.trim();
        if bool::from(Source(raw)) {
            return <(Self, Vec<Option<String>>, Self, Self)>::from(ScriptSource(raw)).3;
        }
        if raw.starts_with('{') {
            let Some(command) =
                Option::<String>::from(JsObjectProperty(raw, &["cmd", "command", "script"]))
            else {
                return Self::new();
            };
            let directory = Option::<String>::from(JsObjectProperty(raw, &["workdir", "cwd"]));
            return Self::from(CommandFiles(&command, directory.as_deref()));
        }
        Self::from(CommandFiles(raw, None))
    }
}

struct SourceParts<'a>(&'a str);

impl<'a> From<SourceParts<'a>> for Vec<&'a str> {
    fn from(input: SourceParts<'a>) -> Self {
        let source = input.0;
        let mut parts = Self::new();
        let mut start = 0;
        let mut cursor = 0;
        while let Some(remaining) = source.get(cursor..)
            && let Some(character) = remaining.chars().next()
        {
            if let Some(length) = Option::<usize>::from(JsQuotedLength(remaining)) {
                cursor += length;
                continue;
            }
            if character == '\\' {
                cursor += character.len_utf8();
                if let Some(character) = source.get(cursor..).and_then(|s| s.chars().next()) {
                    cursor += character.len_utf8();
                }
                continue;
            }
            if matches!(character, ';' | '\n' | '|' | '&') {
                let command = source.get(start..cursor).unwrap_or_default().trim();
                if !command.is_empty() {
                    parts.push(command);
                }
                start = cursor + character.len_utf8();
            }
            cursor += character.len_utf8();
        }
        let command = source.get(start..).unwrap_or_default().trim();
        if !command.is_empty() {
            parts.push(command);
        }
        parts
    }
}

#[derive(Clone, Copy)]
struct ScriptSource<'a>(&'a str);

#[derive(Clone, Copy)]
pub(crate) struct ScriptEdits<'a>(pub(crate) &'a str);

impl From<ScriptEdits<'_>> for Vec<String> {
    fn from(input: ScriptEdits<'_>) -> Self {
        <(Self, Vec<Option<String>>, Self, Self)>::from(ScriptSource(input.0)).2
    }
}

struct CommandFiles<'a>(&'a str, Option<&'a str>);

impl From<CommandFiles<'_>> for Vec<String> {
    fn from(input: CommandFiles<'_>) -> Self {
        let CommandFiles(command, directory) = input;
        let mut files = Self::new();
        if bool::from(Source(command)) {
            for path in Self::from(Source(command)) {
                let mut step = ExploreStep::Read { path };
                if let Some(directory) = directory {
                    step = ExploreStep::from((step, Path::new(directory)));
                }
                if let ExploreStep::Read { path } = step {
                    files.push(path);
                }
            }
            return files;
        }
        let Some(steps) = Option::<Vec<ExploreStep>>::from(Source(command)) else {
            return files;
        };
        for mut step in steps {
            if let Some(directory) = directory {
                step = ExploreStep::from((step, Path::new(directory)));
            }
            if let ExploreStep::Read { path } = step {
                files.push(path);
            }
        }
        files
    }
}

impl From<ScriptSource<'_>> for (Vec<String>, Vec<Option<String>>, Vec<String>, Vec<String>) {
    fn from(input: ScriptSource<'_>) -> Self {
        let raw = input.0;
        let mut commands = Vec::new();
        let mut shells = Vec::new();
        let mut edits = Vec::new();
        let mut files = Vec::new();
        let mut cursor = 0;
        while let Some(remaining) = raw.get(cursor..)
            && let Some(character) = remaining.chars().next()
        {
            if remaining.starts_with("//") {
                cursor += remaining.find('\n').unwrap_or(remaining.len());
                continue;
            }
            if let Some(length) = Option::<usize>::from(JsQuotedLength(remaining)) {
                cursor += length;
                continue;
            }
            if let Some(arguments) = remaining.strip_prefix("tools.apply_patch(") {
                let arguments = arguments.trim_start();
                if let Some(length) = Option::<usize>::from(JsQuotedLength(arguments)) {
                    if let Some(patch) = arguments
                        .get(..length)
                        .and_then(|slice| Option::<String>::from(JsStringLiteral(slice)))
                    {
                        for line in patch.lines() {
                            for prefix in
                                ["*** Update File: ", "*** Add File: ", "*** Delete File: "]
                            {
                                if let Some(path) = line.strip_prefix(prefix) {
                                    edits.push(path.to_string());
                                }
                            }
                        }
                    }
                    cursor = raw.len() - arguments.len() + length;
                    continue;
                }
            }
            if let Some(arguments) = remaining.strip_prefix("tools.exec_command(") {
                let arguments = arguments.trim_start();
                if arguments.starts_with('{') {
                    let length = usize::from(JsValueLength(arguments));
                    let arg_obj = arguments.get(..length).unwrap_or_default();
                    if let Some(command) = Option::<String>::from(JsObjectProperty(
                        arg_obj,
                        &["cmd", "command", "script"],
                    )) {
                        shells.push(Option::<String>::from(JsObjectProperty(
                            arg_obj,
                            &["shell"],
                        )));
                        let directory =
                            Option::<String>::from(JsObjectProperty(arg_obj, &["workdir", "cwd"]));
                        files.extend(Vec::<String>::from(CommandFiles(
                            &command,
                            directory.as_deref(),
                        )));
                        commands.push(command);
                    }
                    cursor = raw.len() - arguments.len() + length;
                    continue;
                }
            }
            cursor += character.len_utf8();
        }
        (commands, shells, edits, files)
    }
}

struct JsObjectProperty<'a>(&'a str, &'a [&'a str]);

impl From<JsObjectProperty<'_>> for Option<String> {
    fn from(input: JsObjectProperty<'_>) -> Self {
        let JsObjectProperty(raw, names) = input;
        let mut remaining = raw.strip_prefix('{')?.trim_start();
        while !remaining.is_empty() && !remaining.starts_with('}') {
            let key_length = Option::<usize>::from(JsQuotedLength(remaining))
                .unwrap_or_else(|| remaining.find(':').unwrap_or(remaining.len()));
            let (raw_key, after_key) = remaining.split_at_checked(key_length)?;
            let key = raw_key.trim().trim_matches(['\'', '"']);
            remaining = after_key.trim_start().strip_prefix(':')?.trim_start();
            let length = usize::from(JsValueLength(remaining));
            let (raw_value, after_value) = remaining.split_at_checked(length)?;
            if names.contains(&key) {
                return Self::from(JsStringLiteral(raw_value));
            }
            remaining = after_value.trim_start().strip_prefix(',')?.trim_start();
        }
        None
    }
}

struct JsQuotedLength<'a>(&'a str);

impl From<JsQuotedLength<'_>> for Option<usize> {
    fn from(input: JsQuotedLength<'_>) -> Self {
        let quote = input.0.chars().next()?;
        if !matches!(quote, '\'' | '"' | '`') {
            return None;
        }
        let mut escaped = false;
        for (index, character) in input.0.char_indices().skip(1) {
            if escaped {
                escaped = false;
                continue;
            }
            if character == '\\' {
                escaped = true;
                continue;
            }
            if character == quote {
                return Some(index + character.len_utf8());
            }
        }
        None
    }
}

struct JsValueLength<'a>(&'a str);

impl From<JsValueLength<'_>> for usize {
    fn from(input: JsValueLength<'_>) -> Self {
        if let Some(length) = Option::<Self>::from(JsQuotedLength(input.0)) {
            return length;
        }
        let mut depth = 0usize;
        let mut cursor = 0;
        while let Some(remaining) = input.0.get(cursor..)
            && let Some(character) = remaining.chars().next()
        {
            if let Some(length) = Option::<Self>::from(JsQuotedLength(remaining)) {
                cursor += length;
                continue;
            }
            match character {
                '{' | '[' | '(' => depth += 1,
                '}' | ']' | ')' if depth == 0 => break,
                '}' | ']' | ')' => {
                    depth -= 1;
                    if depth == 0 {
                        cursor += 1;
                        break;
                    }
                }
                ',' if depth == 0 => break,
                _ => {}
            }
            cursor += character.len_utf8();
        }
        cursor
    }
}

struct JsStringLiteral<'a>(&'a str);

impl From<JsStringLiteral<'_>> for Option<String> {
    fn from(input: JsStringLiteral<'_>) -> Self {
        if input.0.starts_with('"') {
            return serde_json::from_str(input.0).ok();
        }
        let content = input.0.strip_prefix('\'')?.strip_suffix('\'')?;
        let mut characters = content.chars();
        let mut value = String::new();
        while let Some(character) = characters.next() {
            if character != '\\' {
                value.push(character);
                continue;
            }
            let escaped = characters.next()?;
            value.push(match escaped {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '\'' => '\'',
                '"' => '"',
                '\\' => '\\',
                _ => return None,
            });
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_real_commands_from_batched_javascript_without_parsing_quoted_examples() {
        let raw = r#"const example = "tools.exec_command({cmd:'cargo build'})";
text(await tools.exec_command({workdir: directory, cmd:"sed -n '1,20p' 'a file.rs'; rg -n 'foo|bar' src -g '*.rs'"}));
text(await tools.exec_command({cmd:'ls tests'}));"#;
        let (source, _) = Option::<(String, Option<String>)>::from(Source(raw)).unwrap();
        assert_eq!(
            source,
            "sed -n '1,20p' 'a file.rs'; rg -n 'foo|bar' src -g '*.rs'\nls tests"
        );
        assert_eq!(
            Option::<Vec<ExploreStep>>::from(Source(&source)).unwrap(),
            [
                ExploreStep::Read {
                    path: "a file.rs".into()
                },
                ExploreStep::Search {
                    query: "foo|bar".into(),
                    path: "src".into()
                },
                ExploreStep::List {
                    path: "tests".into()
                },
            ]
        );
    }

    #[test]
    fn keeps_execution_and_file_changes_out_of_exploration() {
        for source in [
            "cargo test",
            "rg foo src && cargo test",
            "sed -i '' 's/old/new/' src.rs",
            "cat $(secret_command)",
            "cat input > output",
            "bash -c \"cat input\" > output",
            "sh -c \"cat input\" < source",
            "zsh -c \"cat input\" >> output",
            "find . -delete",
            "find . -name '*.tmp' -exec rm -rf {} +",
            "find . -ok rm {} ';'",
            "find . -fprint /tmp/out.txt",
        ] {
            assert!(
                Option::<Vec<ExploreStep>>::from(Source(source)).is_none(),
                "{source}"
            );
        }
        assert!(
            Option::<Vec<ExploreStep>>::from(Source("rg -i 'foo;bar' src | head -20")).is_some()
        );
    }

    #[test]
    fn identifies_files_changed_by_a_wrapped_patch_without_executing_the_script() {
        let raw = r#"text(await tools.apply_patch("*** Begin Patch\n*** Update File: a.rs\n@@\n-old\n+new\n*** Add File: b.rs\n+new\n*** End Patch"));"#;
        assert_eq!(Vec::<String>::from(ScriptEdits(raw)), ["a.rs", "b.rs"]);
    }

    #[test]
    fn join_directory_preserves_posix_backslashes_and_windows_separators() {
        assert_eq!(
            String::from(JoinedPath("file.rs", Path::new(r"/tmp/a\"))),
            r"/tmp/a\/file.rs"
        );
        assert_eq!(
            String::from(JoinedPath("src/lib.rs", Path::new("/work/repo"))),
            "/work/repo/src/lib.rs"
        );
        assert_eq!(
            String::from(JoinedPath("src\\lib.rs", Path::new(r"C:\work\repo"))),
            r"C:\work\repo\src\lib.rs"
        );
        assert_eq!(
            String::from(JoinedPath("a.rs", Path::new(r"C:\"))),
            r"C:\a.rs"
        );
        assert_eq!(
            String::from(JoinedPath("a.rs", Path::new(r"\\server\share"))),
            r"\\server\share\a.rs"
        );
    }
}
