use syntect::highlighting::FontStyle;

use super::{Palette, PaletteColour, Token};

pub const GITHUB_LIGHT: Palette = Palette {
    background: PaletteColour::hex(0xffffff),
    foreground: PaletteColour::hex(0x1f2328),
    selection: PaletteColour::hex(0x4ac26b),
    line_highlight: PaletteColour::hex(0xeaeef2),
    caret: PaletteColour::hex(0x0969da),
    ansi: [
        PaletteColour::hex(0x24292f),
        PaletteColour::hex(0xcf222e),
        PaletteColour::hex(0x116329),
        PaletteColour::hex(0x4d2d00),
        PaletteColour::hex(0x0969da),
        PaletteColour::hex(0x8250df),
        PaletteColour::hex(0x1b7c83),
        PaletteColour::hex(0x6e7781),
        PaletteColour::hex(0x57606a),
        PaletteColour::hex(0xa40e26),
        PaletteColour::hex(0x1a7f37),
        PaletteColour::hex(0x633c01),
        PaletteColour::hex(0x218bff),
        PaletteColour::hex(0xa475f9),
        PaletteColour::hex(0x3192aa),
        PaletteColour::hex(0x8c959f),
    ],
    tokens: &[
        Token {
            scope: "comment, punctuation.definition.comment, string.comment",
            colour: PaletteColour::hex(0x6e7781),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant.other.placeholder, constant.character",
            colour: PaletteColour::hex(0xcf222e),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant, entity.name.constant, variable.other.constant, variable.other.enummember, variable.language, entity",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name, meta.export.default, meta.definition.variable",
            colour: PaletteColour::hex(0x953800),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable.parameter.function, meta.jsx.children, meta.block, meta.tag.attributes, entity.name.constant, meta.object.member, meta.embedded.expression",
            colour: PaletteColour::hex(0x1f2328),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name.function",
            colour: PaletteColour::hex(0x8250df),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name.tag, support.class.component",
            colour: PaletteColour::hex(0x116329),
            style: FontStyle::empty(),
        },
        Token {
            scope: "keyword",
            colour: PaletteColour::hex(0xcf222e),
            style: FontStyle::empty(),
        },
        Token {
            scope: "storage, storage.type",
            colour: PaletteColour::hex(0xcf222e),
            style: FontStyle::empty(),
        },
        Token {
            scope: "storage.modifier.package, storage.modifier.import, storage.type.java",
            colour: PaletteColour::hex(0x1f2328),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string, string punctuation.section.embedded source",
            colour: PaletteColour::hex(0x0a3069),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.property-name",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable",
            colour: PaletteColour::hex(0x953800),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable.other",
            colour: PaletteColour::hex(0x1f2328),
            style: FontStyle::empty(),
        },
        Token {
            scope: "invalid.broken",
            colour: PaletteColour::hex(0x82071e),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.deprecated",
            colour: PaletteColour::hex(0x82071e),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.illegal",
            colour: PaletteColour::hex(0x82071e),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.unimplemented",
            colour: PaletteColour::hex(0x82071e),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "carriage-return",
            colour: PaletteColour::hex(0xf6f8fa),
            style: FontStyle::ITALIC.union(FontStyle::UNDERLINE),
        },
        Token {
            scope: "message.error",
            colour: PaletteColour::hex(0x82071e),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string variable",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::empty(),
        },
        Token {
            scope: "source.regexp, string.regexp",
            colour: PaletteColour::hex(0x0a3069),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string.regexp.character-class, string.regexp constant.character.escape, string.regexp source.ruby.embedded, string.regexp string.regexp.arbitrary-repitition",
            colour: PaletteColour::hex(0x0a3069),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string.regexp constant.character.escape",
            colour: PaletteColour::hex(0x116329),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "support.constant",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support.variable",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support.type.property-name.json",
            colour: PaletteColour::hex(0x116329),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.module-reference",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::empty(),
        },
        Token {
            scope: "punctuation.definition.list.begin.markdown",
            colour: PaletteColour::hex(0x953800),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.heading, markup.heading entity.name",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "markup.quote",
            colour: PaletteColour::hex(0x116329),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.italic",
            colour: PaletteColour::hex(0x1f2328),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "markup.bold",
            colour: PaletteColour::hex(0x1f2328),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "markup.inline.raw",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.deleted, meta.diff.header.from-file, punctuation.definition.deleted",
            colour: PaletteColour::hex(0x82071e),
            style: FontStyle::empty(),
        },
        Token {
            scope: "punctuation.section.embedded",
            colour: PaletteColour::hex(0xcf222e),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.inserted, meta.diff.header.to-file, punctuation.definition.inserted",
            colour: PaletteColour::hex(0x116329),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.changed, punctuation.definition.changed",
            colour: PaletteColour::hex(0x953800),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.ignored, markup.untracked",
            colour: PaletteColour::hex(0xeaeef2),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.diff.range",
            colour: PaletteColour::hex(0x8250df),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "meta.diff.header",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.separator",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "meta.output",
            colour: PaletteColour::hex(0x0550ae),
            style: FontStyle::empty(),
        },
        Token {
            scope: "brackethighlighter.tag, brackethighlighter.curly, brackethighlighter.round, brackethighlighter.square, brackethighlighter.angle, brackethighlighter.quote",
            colour: PaletteColour::hex(0x57606a),
            style: FontStyle::empty(),
        },
        Token {
            scope: "brackethighlighter.unmatched",
            colour: PaletteColour::hex(0x82071e),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant.other.reference.link, string.other.link",
            colour: PaletteColour::hex(0x0a3069),
            style: FontStyle::empty(),
        },
    ],
};
