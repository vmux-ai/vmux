use syntect::highlighting::FontStyle;

use super::{Palette, PaletteColour, Token};

pub const GITHUB_DARK: Palette = Palette {
    background: PaletteColour([0x0d, 0x11, 0x17]),
    foreground: PaletteColour([0xe6, 0xed, 0xf3]),
    selection: PaletteColour([0x3f, 0xb9, 0x50]),
    line_highlight: PaletteColour([0x6e, 0x76, 0x81]),
    caret: PaletteColour([0x2f, 0x81, 0xf7]),
    ansi: [
        PaletteColour([0x48, 0x4f, 0x58]),
        PaletteColour([0xff, 0x7b, 0x72]),
        PaletteColour([0x3f, 0xb9, 0x50]),
        PaletteColour([0xd2, 0x99, 0x22]),
        PaletteColour([0x58, 0xa6, 0xff]),
        PaletteColour([0xbc, 0x8c, 0xff]),
        PaletteColour([0x39, 0xc5, 0xcf]),
        PaletteColour([0xb1, 0xba, 0xc4]),
        PaletteColour([0x6e, 0x76, 0x81]),
        PaletteColour([0xff, 0xa1, 0x98]),
        PaletteColour([0x56, 0xd3, 0x64]),
        PaletteColour([0xe3, 0xb3, 0x41]),
        PaletteColour([0x79, 0xc0, 0xff]),
        PaletteColour([0xd2, 0xa8, 0xff]),
        PaletteColour([0x56, 0xd4, 0xdd]),
        PaletteColour([0xff, 0xff, 0xff]),
    ],
    tokens: &[
        Token {
            scope: "comment, punctuation.definition.comment, string.comment",
            colour: PaletteColour([0x8b, 0x94, 0x9e]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant.other.placeholder, constant.character",
            colour: PaletteColour([0xff, 0x7b, 0x72]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant, entity.name.constant, variable.other.constant, variable.other.enummember, variable.language, entity",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name, meta.export.default, meta.definition.variable",
            colour: PaletteColour([0xff, 0xa6, 0x57]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable.parameter.function, meta.jsx.children, meta.block, meta.tag.attributes, entity.name.constant, meta.object.member, meta.embedded.expression",
            colour: PaletteColour([0xe6, 0xed, 0xf3]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name.function",
            colour: PaletteColour([0xd2, 0xa8, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name.tag, support.class.component",
            colour: PaletteColour([0x7e, 0xe7, 0x87]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "keyword",
            colour: PaletteColour([0xff, 0x7b, 0x72]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "storage, storage.type",
            colour: PaletteColour([0xff, 0x7b, 0x72]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "storage.modifier.package, storage.modifier.import, storage.type.java",
            colour: PaletteColour([0xe6, 0xed, 0xf3]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string, string punctuation.section.embedded source",
            colour: PaletteColour([0xa5, 0xd6, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.property-name",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable",
            colour: PaletteColour([0xff, 0xa6, 0x57]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable.other",
            colour: PaletteColour([0xe6, 0xed, 0xf3]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "invalid.broken",
            colour: PaletteColour([0xff, 0xa1, 0x98]),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.deprecated",
            colour: PaletteColour([0xff, 0xa1, 0x98]),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.illegal",
            colour: PaletteColour([0xff, 0xa1, 0x98]),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.unimplemented",
            colour: PaletteColour([0xff, 0xa1, 0x98]),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "carriage-return",
            colour: PaletteColour([0xf0, 0xf6, 0xfc]),
            style: FontStyle::ITALIC.union(FontStyle::UNDERLINE),
        },
        Token {
            scope: "message.error",
            colour: PaletteColour([0xff, 0xa1, 0x98]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string variable",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "source.regexp, string.regexp",
            colour: PaletteColour([0xa5, 0xd6, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string.regexp.character-class, string.regexp constant.character.escape, string.regexp source.ruby.embedded, string.regexp string.regexp.arbitrary-repitition",
            colour: PaletteColour([0xa5, 0xd6, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string.regexp constant.character.escape",
            colour: PaletteColour([0x7e, 0xe7, 0x87]),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "support.constant",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support.variable",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support.type.property-name.json",
            colour: PaletteColour([0x7e, 0xe7, 0x87]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.module-reference",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "punctuation.definition.list.begin.markdown",
            colour: PaletteColour([0xff, 0xa6, 0x57]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.heading, markup.heading entity.name",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "markup.quote",
            colour: PaletteColour([0x7e, 0xe7, 0x87]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.italic",
            colour: PaletteColour([0xe6, 0xed, 0xf3]),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "markup.bold",
            colour: PaletteColour([0xe6, 0xed, 0xf3]),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "markup.inline.raw",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.deleted, meta.diff.header.from-file, punctuation.definition.deleted",
            colour: PaletteColour([0xff, 0xa1, 0x98]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "punctuation.section.embedded",
            colour: PaletteColour([0xff, 0x7b, 0x72]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.inserted, meta.diff.header.to-file, punctuation.definition.inserted",
            colour: PaletteColour([0x7e, 0xe7, 0x87]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.changed, punctuation.definition.changed",
            colour: PaletteColour([0xff, 0xa6, 0x57]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.ignored, markup.untracked",
            colour: PaletteColour([0x16, 0x1b, 0x22]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.diff.range",
            colour: PaletteColour([0xd2, 0xa8, 0xff]),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "meta.diff.header",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.separator",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "meta.output",
            colour: PaletteColour([0x79, 0xc0, 0xff]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "brackethighlighter.tag, brackethighlighter.curly, brackethighlighter.round, brackethighlighter.square, brackethighlighter.angle, brackethighlighter.quote",
            colour: PaletteColour([0x8b, 0x94, 0x9e]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "brackethighlighter.unmatched",
            colour: PaletteColour([0xff, 0xa1, 0x98]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant.other.reference.link, string.other.link",
            colour: PaletteColour([0xa5, 0xd6, 0xff]),
            style: FontStyle::empty(),
        },
    ],
};
