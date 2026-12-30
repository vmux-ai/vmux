use unicode_width::UnicodeWidthChar;

#[derive(Clone, Copy)]
pub(crate) struct DisplayCells<'a> {
    text: &'a str,
}

impl<'a> From<&'a str> for DisplayCells<'a> {
    fn from(text: &'a str) -> Self {
        Self { text }
    }
}

impl From<DisplayCells<'_>> for u32 {
    fn from(display: DisplayCells<'_>) -> Self {
        let mut cells = 0;
        for character in display.text.chars() {
            cells += CharCells::from(character).0;
        }
        cells
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CellCharIndex(pub(crate) usize);

impl From<(&str, u32)> for CellCharIndex {
    fn from((text, cell): (&str, u32)) -> Self {
        let mut cells = 0;
        for (index, character) in text.chars().enumerate() {
            if cells >= cell {
                return Self(index);
            }
            let width = CharCells::from(character).0;
            if cells + width > cell {
                return Self(index);
            }
            cells += width;
        }
        Self(text.chars().count())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CharCells(pub(crate) u32);

impl From<char> for CharCells {
    fn from(character: char) -> Self {
        Self(UnicodeWidthChar::width(character).unwrap_or(0) as u32)
    }
}
