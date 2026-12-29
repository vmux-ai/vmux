use syntect::highlighting::FontStyle;

use super::{Palette, PaletteColour, Token};

pub const GITHUB_LIGHT: Palette = Palette {
    background: PaletteColour([0xff, 0xff, 0xff]),
    foreground: PaletteColour([0x1f, 0x23, 0x28]),
    selection: PaletteColour([0x4a, 0xc2, 0x6b]),
    line_highlight: PaletteColour([0xea, 0xee, 0xf2]),
    caret: PaletteColour([0x09, 0x69, 0xda]),
    ansi: [
        PaletteColour([0x24, 0x29, 0x2f]),
        PaletteColour([0xcf, 0x22, 0x2e]),
        PaletteColour([0x11, 0x63, 0x29]),
        PaletteColour([0x4d, 0x2d, 0x00]),
        PaletteColour([0x09, 0x69, 0xda]),
        PaletteColour([0x82, 0x50, 0xdf]),
        PaletteColour([0x0f, 0x76, 0x6e]),
        PaletteColour([0x6e, 0x77, 0x81]),
        PaletteColour([0x57, 0x60, 0x6a]),
        PaletteColour([0xa4, 0x0e, 0x26]),
        PaletteColour([0x1a, 0x7f, 0x37]),
        PaletteColour([0x63, 0x3c, 0x01]),
        PaletteColour([0x21, 0x8b, 0xff]),
        PaletteColour([0xa4, 0x75, 0xf9]),
        PaletteColour([0x0e, 0x74, 0x90]),
        PaletteColour([0x8c, 0x95, 0x9f]),
    ],
    tokens: &[
        Token {
            scope: "comment, punctuation.definition.comment, string.comment",
            colour: PaletteColour([0x6e, 0x77, 0x81]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant.other.placeholder, constant.character",
            colour: PaletteColour([0xcf, 0x22, 0x2e]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant, entity.name.constant, variable.other.constant, variable.other.enummember, variable.language, entity",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name, meta.export.default, meta.definition.variable",
            colour: PaletteColour([0x95, 0x38, 0x00]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable.parameter.function, meta.jsx.children, meta.block, meta.tag.attributes, entity.name.constant, meta.object.member, meta.embedded.expression",
            colour: PaletteColour([0x1f, 0x23, 0x28]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name.function",
            colour: PaletteColour([0x82, 0x50, 0xdf]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "entity.name.tag, support.class.component",
            colour: PaletteColour([0x11, 0x63, 0x29]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "keyword",
            colour: PaletteColour([0xcf, 0x22, 0x2e]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "storage, storage.type",
            colour: PaletteColour([0xcf, 0x22, 0x2e]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "storage.modifier.package, storage.modifier.import, storage.type.java",
            colour: PaletteColour([0x1f, 0x23, 0x28]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string, string punctuation.section.embedded source",
            colour: PaletteColour([0x0a, 0x30, 0x69]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.property-name",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable",
            colour: PaletteColour([0x95, 0x38, 0x00]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "variable.other",
            colour: PaletteColour([0x1f, 0x23, 0x28]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "invalid.broken",
            colour: PaletteColour([0x82, 0x07, 0x1e]),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.deprecated",
            colour: PaletteColour([0x82, 0x07, 0x1e]),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.illegal",
            colour: PaletteColour([0x82, 0x07, 0x1e]),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "invalid.unimplemented",
            colour: PaletteColour([0x82, 0x07, 0x1e]),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "carriage-return",
            colour: PaletteColour([0xf6, 0xf8, 0xfa]),
            style: FontStyle::ITALIC.union(FontStyle::UNDERLINE),
        },
        Token {
            scope: "message.error",
            colour: PaletteColour([0x82, 0x07, 0x1e]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string variable",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "source.regexp, string.regexp",
            colour: PaletteColour([0x0a, 0x30, 0x69]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string.regexp.character-class, string.regexp constant.character.escape, string.regexp source.ruby.embedded, string.regexp string.regexp.arbitrary-repitition",
            colour: PaletteColour([0x0a, 0x30, 0x69]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "string.regexp constant.character.escape",
            colour: PaletteColour([0x11, 0x63, 0x29]),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "support.constant",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support.variable",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "support.type.property-name.json",
            colour: PaletteColour([0x11, 0x63, 0x29]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.module-reference",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "punctuation.definition.list.begin.markdown",
            colour: PaletteColour([0x95, 0x38, 0x00]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.heading, markup.heading entity.name",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "markup.quote",
            colour: PaletteColour([0x11, 0x63, 0x29]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.italic",
            colour: PaletteColour([0x1f, 0x23, 0x28]),
            style: FontStyle::ITALIC,
        },
        Token {
            scope: "markup.bold",
            colour: PaletteColour([0x1f, 0x23, 0x28]),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "markup.inline.raw",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.deleted, meta.diff.header.from-file, punctuation.definition.deleted",
            colour: PaletteColour([0x82, 0x07, 0x1e]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "punctuation.section.embedded",
            colour: PaletteColour([0xcf, 0x22, 0x2e]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.inserted, meta.diff.header.to-file, punctuation.definition.inserted",
            colour: PaletteColour([0x11, 0x63, 0x29]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.changed, punctuation.definition.changed",
            colour: PaletteColour([0x95, 0x38, 0x00]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "markup.ignored, markup.untracked",
            colour: PaletteColour([0xea, 0xee, 0xf2]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.diff.range",
            colour: PaletteColour([0x82, 0x50, 0xdf]),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "meta.diff.header",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "meta.separator",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::BOLD,
        },
        Token {
            scope: "meta.output",
            colour: PaletteColour([0x05, 0x50, 0xae]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "brackethighlighter.tag, brackethighlighter.curly, brackethighlighter.round, brackethighlighter.square, brackethighlighter.angle, brackethighlighter.quote",
            colour: PaletteColour([0x57, 0x60, 0x6a]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "brackethighlighter.unmatched",
            colour: PaletteColour([0x82, 0x07, 0x1e]),
            style: FontStyle::empty(),
        },
        Token {
            scope: "constant.other.reference.link, string.other.link",
            colour: PaletteColour([0x0a, 0x30, 0x69]),
            style: FontStyle::empty(),
        },
    ],
};
