use std::fmt;

use dioxus::prelude::*;

use crate::cn::cn;

#[component]
pub fn MatrixRain(
    accent_rgb: String,
    words: Vec<String>,
    #[props(default = RainColumn::DEFAULT_COLUMNS)] columns: usize,
) -> Element {
    let accent = Accent::from(accent_rgb.as_str());
    let head = format!(
        "light-dark(color-mix(in oklab, {accent} 72%, black), color-mix(in oklab, {accent} 68%, white))"
    );
    let trail = format!("color-mix(in oklab, {accent} 52%, transparent)");
    let words: Vec<Vec<char>> = words
        .iter()
        .filter(|word| !word.is_empty())
        .map(|word| word.chars().collect())
        .collect();

    rsx! {
        div {
            class: "absolute inset-0 overflow-hidden font-mono text-[16px] leading-[16px]",
            "aria-hidden": "true",
            style: "--vmux-rain-head:{head};--vmux-rain-trail:{trail};",

            for index in 0..columns {
                {
                    let column = RainColumn::from((index, columns, words.as_slice()));
                    rsx! {
                        div {
                            key: "{index}",
                            class: "absolute top-0 whitespace-pre",
                            style: "{column.style}",
                            div {
                                class: "absolute left-0 top-0 text-[var(--vmux-rain-trail)] [-webkit-mask-image:linear-gradient(to_bottom,transparent_0%,rgb(0_0_0/.08)_18%,rgb(0_0_0/.4)_65%,#000_100%)] [-webkit-mask-repeat:no-repeat] [-webkit-mask-size:100%_320px] [mask-image:linear-gradient(to_bottom,transparent_0%,rgb(0_0_0/.08)_18%,rgb(0_0_0/.4)_65%,#000_100%)] [mask-repeat:no-repeat] [mask-size:100%_320px] motion-reduce:!animate-none motion-reduce:opacity-[0.08] motion-reduce:[-webkit-mask-image:none] motion-reduce:[mask-image:none]",
                                style: "{column.animation_style}",
                                "{column.glyphs}"
                            }
                            div {
                                class: "absolute left-0 top-0 text-[var(--vmux-rain-head)] [text-shadow:0_0_8px_var(--vmux-rain-head)] [-webkit-mask-image:linear-gradient(to_bottom,transparent_0%,transparent_88%,#000_96%,transparent_100%)] [-webkit-mask-repeat:no-repeat] [-webkit-mask-size:100%_320px] [mask-image:linear-gradient(to_bottom,transparent_0%,transparent_88%,#000_96%,transparent_100%)] [mask-repeat:no-repeat] [mask-size:100%_320px] motion-reduce:hidden",
                                style: "{column.animation_style}",
                                "{column.glyphs}"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn MatrixLoader(
    label: String,
    #[props(default)] words: Vec<String>,
    #[props(default = "h-full w-full".to_string())] class: String,
    #[props(default = RainColumn::DEFAULT_COLUMNS)] columns: usize,
) -> Element {
    let words = if words.is_empty() {
        vec!["VMUX".to_string()]
    } else {
        words
    };

    rsx! {
        div {
            class: cn(["overflow-hidden", class.as_str()]),
            role: "status",
            "aria-busy": "true",
            div { class: "relative h-full w-full overflow-hidden bg-background",
                MatrixRain {
                    accent_rgb: "var(--primary)".to_string(),
                    words,
                    columns,
                }
                div { class: "relative z-10 flex h-full w-full items-center justify-center",
                    div { class: "glass max-w-[min(28rem,calc(100%-3rem))] rounded-2xl px-5 py-3 text-center text-sm font-medium text-foreground ring-1 ring-inset ring-border/70 backdrop-blur-xl",
                        "{label}"
                    }
                }
            }
        }
    }
}

struct RainColumn {
    glyphs: String,
    style: String,
    animation_style: String,
}

impl RainColumn {
    const DEFAULT_COLUMNS: usize = 120;
    const COLUMN_GLYPHS: usize = 96;
    const GLYPHS: &'static str = "ｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜﾝ0123456789";
}

impl From<(usize, usize, &[Vec<char>])> for RainColumn {
    fn from((index, columns, words): (usize, usize, &[Vec<char>])) -> Self {
        let noise = |seed: usize| {
            let mut x = (seed as u64)
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            x ^= x >> 33;
            x = x.wrapping_mul(0xff51afd7ed558ccd);
            x ^ (x >> 33)
        };
        let glyphs: Vec<char> = Self::GLYPHS.chars().collect();
        let word = (!words.is_empty() && index % 7 == 3).then(|| &words[index % words.len()]);
        let mut column_glyphs = String::with_capacity(Self::COLUMN_GLYPHS * 2);
        for row in 0..Self::COLUMN_GLYPHS {
            if row > 0 {
                column_glyphs.push('\n');
            }
            let character = match word {
                Some(word) => word[row % word.len()],
                None => glyphs[noise(index * 97 + row) as usize % glyphs.len()],
            };
            column_glyphs.push(character);
        }
        let duration_seconds = 5.0 + (noise(index * 17) % 4500) as f64 / 1000.0;
        let delay_seconds = -((noise(index * 31) % 10_000) as f64 / 10_000.0 * duration_seconds);
        let columns = columns.max(1);
        Self {
            glyphs: column_glyphs,
            style: format!("left:{:.4}%;", index as f64 * 100.0 / columns as f64),
            animation_style: format!(
                "animation:vmux-rain-window {:.3}s linear {:.3}s infinite both;",
                duration_seconds, delay_seconds
            ),
        }
    }
}

struct Accent(String);

impl From<&str> for Accent {
    fn from(accent: &str) -> Self {
        if accent == "var(--primary)" {
            return Self("var(--primary)".to_string());
        }
        let channels = accent
            .split_whitespace()
            .map(str::parse::<u8>)
            .collect::<Result<Vec<_>, _>>();
        match channels.as_deref() {
            Ok([red, green, blue]) => Self(format!("rgb({red} {green} {blue})")),
            _ => Self("var(--primary)".to_string()),
        }
    }
}

impl fmt::Display for Accent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_woven_column_reads_as_the_word_it_was_given() {
        let words = vec!["CLAUDE".chars().collect::<Vec<_>>()];
        let column = RainColumn::from((3, RainColumn::DEFAULT_COLUMNS, words.as_slice()));

        let shown: String = column
            .glyphs
            .chars()
            .filter(|glyph| *glyph != '\n')
            .collect();
        assert_eq!(shown.chars().count(), RainColumn::COLUMN_GLYPHS);
        assert!(shown.starts_with("CLAUDE"), "got {shown}");
    }

    #[test]
    fn adjacent_columns_do_not_share_a_fall() {
        let first = RainColumn::from((10, RainColumn::DEFAULT_COLUMNS, [].as_slice()));
        let second = RainColumn::from((11, RainColumn::DEFAULT_COLUMNS, [].as_slice()));

        assert_ne!(first.animation_style, second.animation_style);
        assert_ne!(first.glyphs, second.glyphs);
    }

    #[test]
    fn accent_accepts_rgb_channels_and_the_primary_theme_token() {
        assert_eq!(Accent::from("251 146 60").0, "rgb(251 146 60)");
        assert_eq!(Accent::from("var(--primary)").0, "var(--primary)");
        assert_eq!(Accent::from("var(--primary);color:red").0, "var(--primary)");
        assert_eq!(Accent::from("oops").0, "var(--primary)");
    }
}
