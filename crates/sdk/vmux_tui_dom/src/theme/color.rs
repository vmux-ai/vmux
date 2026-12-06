#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn lerp(self, other: Self, num: usize, den: usize) -> Self {
        if den == 0 {
            return self;
        }
        let mix = |a: u8, b: u8| -> u8 {
            let a = a as i32;
            let b = b as i32;
            (a + ((b - a) * num as i32) / den as i32).clamp(0, 255) as u8
        };
        Self(
            mix(self.0, other.0),
            mix(self.1, other.1),
            mix(self.2, other.2),
        )
    }

    pub fn lift(self, fg: Self, amount: usize) -> Self {
        self.lerp(fg, amount, 100)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg: Rgb,
    pub fg: Rgb,
    pub muted: Rgb,
    pub header: Rgb,
    pub surface: Rgb,
    pub primary: Rgb,
    pub accent: Rgb,
    pub gold: Rgb,
    pub green: Rgb,
    pub red: Rgb,
    pub cyan: Rgb,
    ansi16: Option<[Rgb; 16]>,
}

impl Palette {
    pub fn from_ansi(bg: Rgb, fg: Rgb, ansi: [Rgb; 16]) -> Self {
        Self {
            bg,
            fg,
            muted: bg.lift(fg, 58),
            header: bg.lift(fg, 7),
            surface: bg.lift(fg, 18),
            primary: ansi[4],
            accent: ansi[5],
            gold: ansi[3],
            green: ansi[2],
            red: ansi[1],
            cyan: ansi[6],
            ansi16: Some(ansi),
        }
    }

    pub(crate) fn from_desktop(colors: [[u8; 3]; 8]) -> Self {
        let rgb = |c: [u8; 3]| Rgb(c[0], c[1], c[2]);
        let bg = rgb(colors[0]);
        let fg = rgb(colors[1]);
        Self {
            bg,
            fg,
            muted: bg.lift(fg, 58),
            header: bg.lift(fg, 7),
            surface: bg.lift(fg, 18),
            primary: rgb(colors[2]),
            accent: rgb(colors[3]),
            gold: rgb(colors[4]),
            green: rgb(colors[5]),
            red: rgb(colors[6]),
            cyan: rgb(colors[7]),
            ansi16: None,
        }
    }

    pub fn ansi(self, index: u8) -> Rgb {
        if let Some(table) = self.ansi16
            && usize::from(index) < table.len()
        {
            return table[usize::from(index)];
        }
        match index {
            0 => self.bg,
            1 => self.red,
            2 => self.green,
            3 => self.gold,
            4 => self.primary,
            5 => self.accent,
            6 => self.cyan,
            7 => self.fg,
            8 => self.muted,
            9 => self.red.lift(self.fg, 20),
            10 => self.green.lift(self.fg, 20),
            11 => self.gold.lift(self.fg, 20),
            12 => self.primary.lift(self.fg, 20),
            13 => self.accent.lift(self.fg, 20),
            14 => self.cyan.lift(self.fg, 20),
            15 => self.fg,
            16..=231 => {
                let n = index - 16;
                let r = n / 36;
                let g = (n % 36) / 6;
                let b = n % 6;
                let map = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Rgb(map(r), map(g), map(b))
            }
            232..=255 => {
                let gray = 8 + (index - 232) * 10;
                Rgb(gray, gray, gray)
            }
        }
    }
}
