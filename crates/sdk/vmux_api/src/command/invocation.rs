use super::ExploreStep;

pub(super) struct ProgramInvocation<'a> {
    pub(super) program: &'a str,
    pub(super) words: &'a [String],
}

impl TryFrom<ProgramInvocation<'_>> for Vec<ExploreStep> {
    type Error = ();

    fn try_from(invocation: ProgramInvocation<'_>) -> Result<Self, Self::Error> {
        const FLAGS: &[&str] = &[
            "-g",
            "--glob",
            "-t",
            "--type",
            "-m",
            "--max-count",
            "-A",
            "-B",
            "-C",
            "-e",
            "-f",
        ];
        let mut positional = Vec::new();
        let mut skip = false;
        for word in &invocation.words[1..] {
            if skip {
                skip = false;
            } else if FLAGS.contains(&word.as_str()) {
                skip = true;
            } else if !word.starts_with('-') {
                positional.push(word.clone());
            }
        }
        let mut steps = Vec::new();
        match invocation.program {
            "rg" if invocation.words.iter().any(|word| word == "--files") => {
                steps.push(ExploreStep::List {
                    path: positional.first().cloned().unwrap_or_else(|| ".".into()),
                })
            }
            "rg" | "grep" => {
                let query = positional.first().ok_or(())?.clone();
                let path = positional
                    .get(1..)
                    .filter(|p| !p.is_empty())
                    .map_or_else(|| ".".into(), |p| p.join(" "));
                steps.push(ExploreStep::Search { query, path });
            }
            "cat" | "bat" => {
                for path in positional {
                    steps.push(ExploreStep::Read { path });
                }
            }
            "sed" => {
                let first = usize::from(
                    !invocation
                        .words
                        .iter()
                        .any(|w| matches!(w.as_str(), "-e" | "-f")),
                );
                for path in positional.iter().skip(first) {
                    steps.push(ExploreStep::Read { path: path.clone() });
                }
            }
            "head" | "tail"
                if positional
                    .iter()
                    .any(|w| w.contains('/') || w.contains('.')) =>
            {
                steps.push(ExploreStep::Read {
                    path: positional.last().ok_or(())?.clone(),
                });
            }
            "ls" | "find" => steps.push(ExploreStep::List {
                path: positional.first().cloned().unwrap_or_else(|| ".".into()),
            }),
            "head" | "tail" | "sort" | "uniq" | "cut" | "wc" => {}
            _ => return Err(()),
        }
        Ok(steps)
    }
}
