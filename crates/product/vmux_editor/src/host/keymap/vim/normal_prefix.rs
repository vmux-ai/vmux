use super::normal::NormalCommands;
use super::operator::{PendingTarget, RepeatedFind};
use super::*;

impl TryFrom<(&mut VimInput<'_>, &str, &mut Vec<EditCommand>)> for NormalCommands {
    type Error = ();

    fn try_from(
        (input, key, out): (&mut VimInput<'_>, &str, &mut Vec<EditCommand>),
    ) -> Result<Self, Self::Error> {
        let single_char = key.chars().next().filter(|c| key.len() == c.len_utf8());
        if input.parser.register_pending {
            input.parser.register_pending = false;
            if let Some(c) = single_char {
                input.parser.register = Some(c);
            }
            return Ok(Self);
        }

        if input.parser.replace_pending {
            input.parser.replace_pending = false;
            let count = input.parser.count.take().unwrap_or(1);
            if let Some(ch) = single_char {
                out.push(ReplaceChar { ch, count });
            }
            return Ok(Self);
        }

        if let Some(c) = single_char
            && c.is_ascii_digit()
            && !(c == '0' && input.parser.count.is_none())
        {
            let d = c as usize - '0' as usize;
            let next = input
                .parser
                .count
                .unwrap_or(0)
                .saturating_mul(10)
                .saturating_add(d)
                .min(VimInput::MAX_COUNT);
            input.parser.count = Some(next);
            return Ok(Self);
        }

        let awaits_literal = input.parser.pending_object.is_some()
            || input.parser.macro_pending.is_some()
            || input.parser.mark_pending.is_some()
            || input.parser.register_pending
            || input.parser.replace_pending
            || input.parser.g_pending
            || input.parser.z_pending;
        if !awaits_literal {
            let find = match key {
                "f" => Some((true, false)),
                "F" => Some((false, false)),
                "t" => Some((true, true)),
                "T" => Some((false, true)),
                _ => None,
            };
            if let Some((forward, till)) = find {
                input.parser.pending_find = Some((forward, till));
                return Ok(Self);
            }
            if key == ";" || key == "," {
                out.extend(RepeatedFind::from((&mut *input, key == ",")).0);
                return Ok(Self);
            }
        }

        if !input.parser.g_pending
            && let Some(operator) = input.parser.pending_op.take()
        {
            out.extend(PendingTarget::from((&mut *input, operator, key)).0);
            return Ok(Self);
        }

        Err(())
    }
}

impl From<(&mut VimInput<'_>, &str)> for PendingTarget {
    fn from((input, key): (&mut VimInput<'_>, &str)) -> Self {
        let g_op = match key {
            "u" => Some((Operator::Lower, 'u')),
            "U" => Some((Operator::Upper, 'U')),
            "~" => Some((Operator::ToggleCase, '~')),
            _ => None,
        };
        if input.parser.pending_op.is_none()
            && let Some((operator, op_key)) = g_op
        {
            input.parser.pending_op = Some(operator);
            input.parser.pending_op_key = Some(op_key);
            input.parser.op_count = input.parser.count.take();
            return Self(vec![]);
        }
        Self(match key {
            "g" => {
                let motion = if input.parser.count.is_some() || input.parser.op_count.is_some() {
                    let n = if input.parser.pending_op.is_some() {
                        input
                            .parser
                            .op_count
                            .take()
                            .unwrap_or(1)
                            .saturating_mul(input.parser.count.take().unwrap_or(1))
                            .clamp(1, VimInput::MAX_COUNT)
                    } else {
                        input.parser.count.take().unwrap_or(1)
                    };
                    Motion::GotoLine(n.saturating_sub(1) as u32)
                } else {
                    Motion::DocStart
                };
                PendingTarget::from((input, motion)).0
            }
            "d" => vec![GotoDefinition],
            "r" => vec![FindReferences],
            "R" => vec![BeginRename],
            "e" => PendingTarget::from((input, Motion::WordEndPrev)).0,
            "E" => PendingTarget::from((input, Motion::BigWordEndPrev)).0,
            "_" => PendingTarget::from((input, Motion::LastNonBlank)).0,
            "0" => PendingTarget::from((input, Motion::LineStart)).0,
            "$" => PendingTarget::from((input, Motion::LineEnd)).0,
            "j" => PendingTarget::from((input, Motion::Down)).0,
            "k" => PendingTarget::from((input, Motion::Up)).0,
            "-" | "+" => vec![UndoTime {
                forward: key == "+",
                count: input.parser.count.take().unwrap_or(1),
            }],
            ";" | "," => vec![ChangeList {
                back: key == ";",
                count: input.parser.count.take().unwrap_or(1),
            }],
            "J" => vec![JoinLines {
                count: input.parser.count.take().unwrap_or(1),
                spaces: false,
            }],
            _ => {
                (
                    input.parser.pending_op,
                    input.parser.pending_op_key,
                    input.parser.op_count,
                ) = (None, None, None);
                vec![]
            }
        })
    }
}
