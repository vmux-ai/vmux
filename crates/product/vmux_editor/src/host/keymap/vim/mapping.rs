use super::*;
use crate::edit::ex::ExLineEdits;
use crate::keymap::mapping::MatchResult;

#[derive(Clone, Copy)]
pub(crate) struct MappedDispatch(pub(crate) bool);

impl From<(&mut VimInput<'_>, &KeyInput, &mut Vec<EditCommand>)> for MappedDispatch {
    fn from((input, k, out): (&mut VimInput<'_>, &KeyInput, &mut Vec<EditCommand>)) -> Self {
        let mut pending = mem::take(&mut input.parser.map_pending);
        pending.push(k.clone());
        match MatchResult::from((&input.parser.mappings, input.mode, pending.as_slice())) {
            MatchResult::Pending => {
                input.parser.map_pending = pending;
                Self(true)
            }
            MatchResult::Expand(rhs) => {
                let mut ex: Option<String> = None;
                for key in &rhs {
                    let Some(body) = ex.as_mut() else {
                        let at_command_start = input.parser.pending_op.is_none()
                            && input.parser.pending_object.is_none()
                            && input.parser.pending_find.is_none()
                            && input.parser.macro_pending.is_none()
                            && input.parser.mark_pending.is_none()
                            && !input.parser.register_pending
                            && !input.parser.replace_pending
                            && !input.parser.g_pending
                            && !input.parser.z_pending;
                        match key.key.as_str() {
                            ":" if input.mode == EditMode::Normal && at_command_start => {
                                ex = Some(String::new());
                            }
                            _ => {
                                let _ = RecordedDispatch::from((&mut *input, key, &mut *out));
                            }
                        }
                        continue;
                    };
                    match key.key.as_str() {
                        "Enter" => {
                            let line = mem::take(body);
                            ex = None;
                            out.extend(ExLineEdits::from(line.as_str()).0);
                        }
                        "Escape" => ex = None,
                        typed => {
                            if let Some(c) =
                                typed.chars().next().filter(|c| typed.len() == c.len_utf8())
                            {
                                body.push(c);
                            }
                        }
                    }
                }
                Self(true)
            }
            MatchResult::Miss => {
                if pending.len() == 1 {
                    return Self(false);
                }
                for key in pending {
                    let _ = RecordedDispatch::from((&mut *input, &key, &mut *out));
                }
                Self(true)
            }
        }
    }
}
