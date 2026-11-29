use syntect::highlighting::FontStyle;

use super::{Palette, PaletteColour, Token};

pub const GITHUB_DARK: Palette = Palette {
    background: PaletteColour::hex(0x0d1117),
    foreground: PaletteColour::hex(0xe6edf3),
    selection: PaletteColour::hex(0x3fb950),
    line_highlight: PaletteColour::hex(0x6e7681),
    caret: PaletteColour::hex(0x2f81f7),
    ansi: [
        PaletteColour::hex(0x484f58),
        PaletteColour::hex(0xff7b72),
        PaletteColour::hex(0x3fb950),
        PaletteColour::hex(0xd29922),
        PaletteColour::hex(0x58a6ff),
        PaletteColour::hex(0xbc8cff),
        PaletteColour::hex(0x39c5cf),
        PaletteColour::hex(0xb1bac4),
        PaletteColour::hex(0x6e7681),
        PaletteColour::hex(0xffa198),
        PaletteColour::hex(0x56d364),
        PaletteColour::hex(0xe3b341),
        PaletteColour::hex(0x79c0ff),
        PaletteColour::hex(0xd2a8ff),
        PaletteColour::hex(0x56d4dd),
        PaletteColour::hex(0xffffff),
    ],
    tokens: &[
        Token {
            scope: "comment, punctuation.definition.comment, string.comment",
            colour: PaletteColour::hex(0x8b949e),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant.other.placeholder, constant.character",
            colour: PaletteColour::hex(0xff7b72),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant, entity.name.constant, variable.other.constant, variable.other.enummember, variable.language, entity",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name, meta.export.default, meta.definition.variable",
            colour: PaletteColour::hex(0xffa657),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable.parameter.function, meta.jsx.children, meta.block, meta.tag.attributes, entity.name.constant, meta.object.member, meta.embedded.expression",
            colour: PaletteColour::hex(0xe6edf3),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name.function",
            colour: PaletteColour::hex(0xd2a8ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name.tag, support.class.component",
            colour: PaletteColour::hex(0x7ee787),
            style: FontStyle::empty(),
        },
        Token {
            scope: "keyword",
            colour: PaletteColour::hex(0xff7b72),
            style: FontStyle::empty(),
        },
        Token {
            scope: "storage, storage.type",
            colour: PaletteColour::hex(0xff7b72),
            style: FontStyle::empty(),
        },
        Token {
            scope: "storage.modifier.package, storage.modifier.import, storage.type.java",
            colour: PaletteColour::hex(0xe6edf3),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string, string punctuation.section.embedded source",
            colour: PaletteColour::hex(0xa5d6ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.property-name",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable",
            colour: PaletteColour::hex(0xffa657),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable.other",
            colour: PaletteColour::hex(0xe6edf3),
            style: FontStyle::empty(),
        },
        Token {
            scope: "invalid.broken",
            colour: PaletteColour::hex(0xffa198),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.deprecated",
            colour: PaletteColour::hex(0xffa198),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.illegal",
            colour: PaletteColour::hex(0xffa198),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.unimplemented",
            colour: PaletteColour::hex(0xffa198),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "carriage-return",
            colour: PaletteColour::hex(0xf0f6fc),
            style: FontStyle::ITALIC.union(FontStyle::UNDERLINE),
        },
        Token {
            scope: "message.error",
            colour: PaletteColour::hex(0xffa198),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string variable",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "source.regexp, string.regexp",
            colour: PaletteColour::hex(0xa5d6ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string.regexp.character-class, string.regexp constant.character.escape, string.regexp source.ruby.embedded, string.regexp string.regexp.arbitrary-repitition",
            colour: PaletteColour::hex(0xa5d6ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string.regexp constant.character.escape",
            colour: PaletteColour::hex(0x7ee787),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "support.constant",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support.variable",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support.type.property-name.json",
            colour: PaletteColour::hex(0x7ee787),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.module-reference",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "punctuation.definition.list.begin.markdown",
            colour: PaletteColour::hex(0xffa657),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.heading, markup.heading entity.name",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "markup.quote",
            colour: PaletteColour::hex(0x7ee787),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.italic",
            colour: PaletteColour::hex(0xe6edf3),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "markup.bold",
            colour: PaletteColour::hex(0xe6edf3),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "markup.inline.raw",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.deleted, meta.diff.header.from-file, punctuation.definition.deleted",
            colour: PaletteColour::hex(0xffa198),
            style: FontStyle::empty(),
        },
        Token {
            scope: "punctuation.section.embedded",
            colour: PaletteColour::hex(0xff7b72),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.inserted, meta.diff.header.to-file, punctuation.definition.inserted",
            colour: PaletteColour::hex(0x7ee787),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.changed, punctuation.definition.changed",
            colour: PaletteColour::hex(0xffa657),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.ignored, markup.untracked",
            colour: PaletteColour::hex(0x161b22),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.diff.range",
            colour: PaletteColour::hex(0xd2a8ff),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "meta.diff.header",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.separator",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "meta.output",
            colour: PaletteColour::hex(0x79c0ff),
            style: FontStyle::empty(),
        },
        Token {
            scope: "brackethighlighter.tag, brackethighlighter.curly, brackethighlighter.round, brackethighlighter.square, brackethighlighter.angle, brackethighlighter.quote",
            colour: PaletteColour::hex(0x8b949e),
            style: FontStyle::empty(),
        },
        Token {
            scope: "brackethighlighter.unmatched",
            colour: PaletteColour::hex(0xffa198),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant.other.reference.link, string.other.link",
            colour: PaletteColour::hex(0xa5d6ff),
            style: FontStyle::empty(),
        },
    ],
};
