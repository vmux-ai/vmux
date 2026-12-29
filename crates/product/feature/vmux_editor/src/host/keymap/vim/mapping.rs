use super::*;
use crate::edit::ex::ExCommand;
use crate::keymap::mapping::MatchResult;

impl VimInput<'_> {
    pub(crate) fn route_through_mappings(&mut self, k: &KeyInput) -> Option<Vec<EditCommand>> {
        let mut pending = mem::take(&mut self.parser.map_pending);
        pending.push(k.clone());
        match self.parser.mappings.match_keys(self.mode, &pending) {
            MatchResult::Pending => {
                self.parser.map_pending = pending;
                Some(vec![])
            }
            MatchResult::Expand(rhs) => Some(self.run_mapping(&rhs)),
            MatchResult::Miss => {
                if pending.len() == 1 {
                    return None;
                }
                let mut out = Vec::new();
                for key in pending {
                    out.extend(self.handle_unmapped(&key));
                }
                Some(out)
            }
        }
    }

    pub(super) fn run_mapping(&mut self, rhs: &[KeyInput]) -> Vec<EditCommand> {
        let mut out = Vec::new();
        let mut ex: Option<String> = None;
        for key in rhs {
            let Some(body) = ex.as_mut() else {
                match key.key.as_str() {
                    ":" if self.mode == EditMode::Normal && self.is_command_start() => {
                        ex = Some(String::new());
                    }
                    _ => out.extend(self.handle_unmapped(key)),
                }
                continue;
            };
            match key.key.as_str() {
                "Enter" => {
                    let line = mem::take(body);
                    ex = None;
                    out.extend(ExCommand::edits_from_line(&line));
                }
                "Escape" => ex = None,
                typed => {
                    if let Some(c) = Self::single_char(typed) {
                        body.push(c);
                    }
                }
            }
        }
        out
    }

    pub(super) fn handle_unmapped(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        self.record_and_dispatch(k)
    }

    pub(super) fn replay(&mut self, inputs: &[Recorded], times: usize) -> Vec<EditCommand> {
        if self.parser.replaying {
            return vec![];
        }
        self.parser.replaying = true;
        let mut out = Vec::new();
        for _ in 0..times.max(1) {
            for input in inputs {
                if let Some(k) = &input.key {
                    out.extend(self.dispatch(k));
                } else if let Some(t) = &input.text {
                    if self.parser.block_insert.is_some() {
                        self.parser.block_text.push_str(t);
                    }
                    if self.mode == EditMode::Replace {
                        out.push(EditCommand::OvertypeText(t.clone()));
                    } else {
                        out.push(EditCommand::InsertText(t.clone()));
                    }
                }
            }
        }
        self.parser.replaying = false;
        out
    }
}
