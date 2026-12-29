use super::*;
use crate::edit::ex::ExCommand;
use crate::keymap::mapping::MatchResult;

impl VimInput<'_> {
    pub(crate) fn route_through_mappings(&mut self, k: &KeyInput) -> Option<Vec<EditCommand>> {
        let mut pending = mem::take(&mut self.parser.map_pending);
        pending.push(k.clone());
        match MatchResult::from((&self.parser.mappings, self.mode, pending.as_slice())) {
            MatchResult::Pending => {
                self.parser.map_pending = pending;
                Some(vec![])
            }
            MatchResult::Expand(rhs) => {
                let mut out = Vec::new();
                let mut ex: Option<String> = None;
                for key in &rhs {
                    let Some(body) = ex.as_mut() else {
                        let at_command_start = self.parser.pending_op.is_none()
                            && self.parser.pending_object.is_none()
                            && self.parser.pending_find.is_none()
                            && self.parser.macro_pending.is_none()
                            && self.parser.mark_pending.is_none()
                            && !self.parser.register_pending
                            && !self.parser.replace_pending
                            && !self.parser.g_pending
                            && !self.parser.z_pending;
                        match key.key.as_str() {
                            ":" if self.mode == EditMode::Normal && at_command_start => {
                                ex = Some(String::new());
                            }
                            _ => out.extend(self.record_and_dispatch(key)),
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
                Some(out)
            }
            MatchResult::Miss => {
                if pending.len() == 1 {
                    return None;
                }
                let mut out = Vec::new();
                for key in pending {
                    out.extend(self.record_and_dispatch(&key));
                }
                Some(out)
            }
        }
    }
}
