use std::iter::repeat_n;

use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::event::{FileIndent, FileLineEnding, FileShapeEvent, FileShapeSet};
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

use crate::host::editing::document::ReshapeRequest;
use crate::host::editor::{Edit, FileView};
use crate::rope::{LineCount, LineSlice, Rope};

pub(super) struct ShapePlugin;

impl Plugin for ShapePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(FileShapeSet,)>::default())
            .add_observer(file_set);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferShape {
    pub indent: FileIndent,
    pub line_ending: FileLineEnding,
}

impl BufferShape {
    const SAMPLE_LINES: usize = 2000;
    const WIDTHS: &'static [u16] = &[2, 4, 8];
}

impl From<&Rope> for BufferShape {
    fn from(rope: &Rope) -> Self {
        let total = LineCount::from(rope).0.min(Self::SAMPLE_LINES);
        let mut crlf = 0usize;
        let mut tabs = 0usize;
        let mut widths = Vec::new();
        for i in 0..total {
            let line: String = LineSlice::from((rope, i)).0.into_iter().collect();
            if line.ends_with("\r\n") {
                crlf += 1;
            }
            let body = line.trim_end_matches(['\n', '\r']);
            match body.chars().next() {
                Some('\t') => tabs += 1,
                Some(' ') => {
                    let spaces = body.chars().take_while(|c| *c == ' ').count();
                    if spaces > 0 && body.len() > spaces {
                        widths.push(spaces);
                    }
                }
                _ => {}
            }
        }
        let line_ending = match crlf * 2 > total {
            true => FileLineEnding::Crlf,
            false => FileLineEnding::Lf,
        };
        if tabs > widths.len() {
            return Self {
                indent: FileIndent {
                    spaces: false,
                    width: 4,
                },
                line_ending,
            };
        }
        let mut best = 4;
        let mut best_hits = 0;
        for candidate in Self::WIDTHS.iter().rev() {
            let mut hits = 0;
            for width in &widths {
                if *width % usize::from(*candidate) == 0 {
                    hits += 1;
                }
            }
            if hits > best_hits {
                best_hits = hits;
                best = *candidate;
            }
        }
        Self {
            indent: FileIndent {
                spaces: true,
                width: best,
            },
            line_ending,
        }
    }
}

pub struct ReindentedText(pub String);

impl From<(&BufferShape, FileIndent, &str)> for ReindentedText {
    fn from((shape, from, text): (&BufferShape, FileIndent, &str)) -> Self {
        let newline = match shape.line_ending {
            FileLineEnding::Crlf => "\r\n",
            FileLineEnding::Lf => "\n",
        };
        let stop = usize::from(from.width).max(1);
        let step = usize::from(shape.indent.width).max(1);
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let (body, terminated) = match line.strip_suffix('\n') {
                Some(body) => (body.strip_suffix('\r').unwrap_or(body), true),
                None => (line, false),
            };
            let mut columns = 0usize;
            let mut lead = 0usize;
            for c in body.chars() {
                match c {
                    '\t' => columns += stop - columns % stop,
                    ' ' => columns += 1,
                    _ => break,
                }
                lead += 1;
            }
            let levels = columns / stop;
            let remainder = columns % stop;
            if shape.indent.spaces {
                out.extend(repeat_n(' ', levels * step + remainder));
            } else {
                out.extend(repeat_n('\t', levels));
                out.extend(repeat_n(' ', remainder));
            }
            out.push_str(body.get(lead..).unwrap_or_default());
            if terminated {
                out.push_str(newline);
            }
        }
        Self(out)
    }
}

fn file_set(
    trigger: On<UiEvent<FileShapeSet>>,
    mut views: Query<(Edit, Has<FileView>)>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let wanted = trigger.event().payload;
    let Ok((mut edit, has_file_view)) = views.get_mut(entity) else {
        return;
    };
    let shape = BufferShape {
        indent: wanted.indent,
        line_ending: wanted.line_ending,
    };
    edit.cache.indent_width = shape.indent.width;
    commands.trigger(ReshapeRequest {
        entity,
        document: Some(edit.core.revision.identity),
        shape,
    });
    if !has_file_view
        || !browsers
            .as_deref()
            .is_some_and(|browsers| can_emit_to(browsers, &entity))
    {
        return;
    }
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        entity,
        &FileShapeEvent {
            indent: shape.indent,
            line_ending: shape.line_ending,
        },
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_space_source_is_not_read_as_four() {
        let rope = Rope::from("fn a() {\n  let x = 1;\n  if x {\n    y();\n  }\n}\n");

        let shape = BufferShape::from(&rope);

        assert!(shape.indent.spaces);
        assert_eq!(shape.indent.width, 2);
        assert_eq!(shape.line_ending, FileLineEnding::Lf);
    }

    #[test]
    fn four_space_source_is_not_read_as_two() {
        let rope = Rope::from(
            "fn a() {\n    let x = 1;\n    if x {\n        y();\n    }\n}\n\nfn b() {\n    z();\n}\n",
        );

        let shape = BufferShape::from(&rope);

        assert!(shape.indent.spaces);
        assert_eq!(shape.indent.width, 4);
    }

    #[test]
    fn eight_space_source_is_not_read_as_four() {
        let rope = Rope::from("fn a() {\n        x();\n}\n");

        assert_eq!(BufferShape::from(&rope).indent.width, 8);
    }

    #[test]
    fn a_tab_indented_file_reports_tabs() {
        let rope = Rope::from("fn a() {\n\tlet x = 1;\n\tlet y = 2;\n}\n");

        let shape = BufferShape::from(&rope);

        assert!(!shape.indent.spaces);
    }

    #[test]
    fn windows_line_endings_are_reported_as_crlf() {
        let rope = Rope::from("a\r\nb\r\nc\r\n");

        assert_eq!(BufferShape::from(&rope).line_ending, FileLineEnding::Crlf);
    }

    impl BufferShape {
        fn spaces(width: u16) -> Self {
            Self {
                indent: FileIndent {
                    spaces: true,
                    width,
                },
                line_ending: FileLineEnding::Lf,
            }
        }

        fn tabs(width: u16) -> Self {
            Self {
                indent: FileIndent {
                    spaces: false,
                    width,
                },
                line_ending: FileLineEnding::Lf,
            }
        }

        fn reindent_detected(self, text: &str) -> String {
            let from = Self::from(&Rope::from(text)).indent;
            ReindentedText::from((&self, from, text)).0
        }
    }

    #[test]
    fn converting_tabs_to_spaces_widens_each_level_to_the_target_width() {
        let out = BufferShape::spaces(4).reindent_detected("fn a() {\n\tb();\n\t\tc();\n}\n");

        assert_eq!(out, "fn a() {\n    b();\n        c();\n}\n");
    }

    #[test]
    fn converting_spaces_to_tabs_folds_whole_levels_and_keeps_the_remainder() {
        let out = ReindentedText::from((
            &BufferShape::tabs(4),
            FileIndent {
                spaces: true,
                width: 4,
            },
            "a\n    b\n      c\n",
        ))
        .0;

        assert_eq!(out, "a\n\tb\n\t  c\n");
    }

    #[test]
    fn a_new_width_reindents_every_level_rather_than_retyping_the_same_columns() {
        let out = BufferShape::spaces(4).reindent_detected("a\n  b\n    c\n");

        assert_eq!(out, "a\n    b\n        c\n");
    }

    #[test]
    fn conversion_leaves_text_after_the_indentation_untouched() {
        let out = BufferShape::spaces(4).reindent_detected("\tlet s = \"\tkeep\tthese\";\n");

        assert_eq!(out, "    let s = \"\tkeep\tthese\";\n");
    }

    #[test]
    fn line_endings_are_rewritten_in_both_directions() {
        let crlf = BufferShape {
            indent: FileIndent {
                spaces: true,
                width: 4,
            },
            line_ending: FileLineEnding::Crlf,
        };

        assert_eq!(crlf.reindent_detected("a\nb\n"), "a\r\nb\r\n");
        assert_eq!(
            BufferShape::spaces(4).reindent_detected("a\r\nb\r\n"),
            "a\nb\n"
        );
    }

    #[test]
    fn a_file_without_a_trailing_newline_does_not_gain_one() {
        assert_eq!(BufferShape::spaces(4).reindent_detected("a\nb"), "a\nb");
        assert_eq!(BufferShape::spaces(4).reindent_detected(""), "");
    }

    #[test]
    fn reshaping_to_the_shape_a_buffer_already_has_is_a_no_op() {
        let text = "fn a() {\n    b();\n        c();\n}\n";
        let shape = BufferShape::from(&Rope::from(text));

        assert_eq!(shape.reindent_detected(text), text);
    }
}
