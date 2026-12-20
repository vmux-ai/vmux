#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendKeysInput<'a> {
    pub tokens: &'a [String],
    pub literal: bool,
    pub hex: bool,
}

impl TryFrom<SendKeysInput<'_>> for Vec<u8> {
    type Error = String;

    fn try_from(input: SendKeysInput<'_>) -> Result<Self, Self::Error> {
        if input.literal && input.hex {
            return Err("--literal and --hex cannot be combined".to_string());
        }
        if input.hex {
            return input.parse_hex();
        }
        let mut out = Vec::new();
        for token in input.tokens {
            if input.literal {
                out.extend_from_slice(token.as_bytes());
            } else {
                out.extend_from_slice(&TmuxKeyToken(token).translate()?);
            }
        }
        Ok(out)
    }
}

impl SendKeysInput<'_> {
    fn parse_hex(self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        for token in self.tokens {
            for part in token.split_whitespace() {
                let trimmed = part
                    .strip_prefix("0x")
                    .or_else(|| part.strip_prefix("0X"))
                    .unwrap_or(part);
                if trimmed.is_empty()
                    || trimmed.len() > 2
                    || !trimmed.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Err(format!("invalid hex byte: {part}"));
                }
                let value = u8::from_str_radix(trimmed, 16)
                    .map_err(|_| format!("invalid hex byte: {part}"))?;
                out.push(value);
            }
        }
        if out.is_empty() {
            return Err("hex input is empty".to_string());
        }
        Ok(out)
    }
}

struct TmuxKeyToken<'a>(&'a str);

impl TmuxKeyToken<'_> {
    fn translate(self) -> Result<Vec<u8>, String> {
        let token = self.0;
        let (mut rest, mut ctrl, mut meta, mut shift) = (token, false, false, false);
        while let Some((flag, next)) = rest
            .strip_prefix("C-")
            .map(|next| (&mut ctrl, next))
            .or_else(|| rest.strip_prefix("M-").map(|next| (&mut meta, next)))
            .or_else(|| rest.strip_prefix("S-").map(|next| (&mut shift, next)))
        {
            if *flag {
                return Err(format!("unknown key name: {token}"));
            }
            *flag = true;
            rest = next;
        }
        if !ctrl && !meta && !shift {
            if let Some(bytes) = NamedTmuxKey(token).bytes() {
                return Ok(bytes.to_vec());
            }
            if let Some(num) = token.strip_prefix('F')
                && !num.is_empty()
                && num.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(format!("unknown key name: {token}"));
            }
            return Ok(token.as_bytes().to_vec());
        }
        if rest.is_empty() {
            return Err(format!("unknown key name: {token}"));
        }
        if ctrl && shift {
            let nav = NamedTmuxKey(rest)
                .csi_nav_final()
                .ok_or_else(|| format!("unknown key name: {token}"))?;
            let modifier = 1 + 1 + u8::from(meta) * 2 + 4;
            return Ok(format!("\x1b[1;{modifier}{nav}").into_bytes());
        }
        let inner = if ctrl {
            if let Some(byte) = Self(rest).ctrl_byte() {
                vec![byte]
            } else if let Some(nav) = NamedTmuxKey(rest).csi_nav_final() {
                let modifier = 1 + u8::from(meta) * 2 + 4;
                return Ok(format!("\x1b[1;{modifier}{nav}").into_bytes());
            } else {
                return Err(format!("unknown key name: {token}"));
            }
        } else if shift {
            NamedTmuxKey(rest)
                .shift_bytes()
                .map(|bytes| bytes.to_vec())
                .ok_or_else(|| format!("unknown key name: {token}"))?
        } else if let Some(named) = NamedTmuxKey(rest).bytes() {
            named.to_vec()
        } else if rest.chars().count() == 1 {
            rest.as_bytes().to_vec()
        } else {
            return Err(format!("unknown key name: {token}"));
        };
        if meta {
            let mut out = Vec::with_capacity(1 + inner.len());
            out.push(0x1b);
            out.extend_from_slice(&inner);
            Ok(out)
        } else {
            Ok(inner)
        }
    }

    fn ctrl_byte(self) -> Option<u8> {
        let rest = self.0;
        if rest.eq_ignore_ascii_case("Space") || rest == "@" {
            return Some(0x00);
        }
        let &[byte] = rest.as_bytes() else {
            return None;
        };
        match byte {
            b'a'..=b'z' => Some(byte - b'a' + 1),
            b'A'..=b'Z' => Some(byte - b'A' + 1),
            b'[' => Some(0x1b),
            b'\\' => Some(0x1c),
            b']' => Some(0x1d),
            b'^' => Some(0x1e),
            b'_' => Some(0x1f),
            b'?' => Some(0x7f),
            _ => None,
        }
    }
}

struct NamedTmuxKey<'a>(&'a str);

impl NamedTmuxKey<'_> {
    fn csi_nav_final(self) -> Option<char> {
        match self.0 {
            "Up" => Some('A'),
            "Down" => Some('B'),
            "Right" => Some('C'),
            "Left" => Some('D'),
            "Home" => Some('H'),
            "End" => Some('F'),
            _ => None,
        }
    }

    fn shift_bytes(self) -> Option<&'static [u8]> {
        match self.0 {
            "Tab" => Some(b"\x1b[Z"),
            "Up" => Some(b"\x1b[1;2A"),
            "Down" => Some(b"\x1b[1;2B"),
            "Right" => Some(b"\x1b[1;2C"),
            "Left" => Some(b"\x1b[1;2D"),
            "Home" => Some(b"\x1b[1;2H"),
            "End" => Some(b"\x1b[1;2F"),
            _ => None,
        }
    }
    fn bytes(self) -> Option<&'static [u8]> {
        match self.0 {
            "Escape" => Some(b"\x1b"),
            "Enter" => Some(b"\r"),
            "Tab" => Some(b"\t"),
            "BTab" => Some(b"\x1b[Z"),
            "BSpace" => Some(b"\x7f"),
            "Space" => Some(b" "),
            "Up" => Some(b"\x1b[A"),
            "Down" => Some(b"\x1b[B"),
            "Right" => Some(b"\x1b[C"),
            "Left" => Some(b"\x1b[D"),
            "Home" => Some(b"\x1b[H"),
            "End" => Some(b"\x1b[F"),
            "PgUp" | "PageUp" | "PPage" => Some(b"\x1b[5~"),
            "PgDn" | "PageDown" | "NPage" => Some(b"\x1b[6~"),
            "DC" => Some(b"\x1b[3~"),
            "IC" => Some(b"\x1b[2~"),
            "F1" => Some(b"\x1bOP"),
            "F2" => Some(b"\x1bOQ"),
            "F3" => Some(b"\x1bOR"),
            "F4" => Some(b"\x1bOS"),
            "F5" => Some(b"\x1b[15~"),
            "F6" => Some(b"\x1b[17~"),
            "F7" => Some(b"\x1b[18~"),
            "F8" => Some(b"\x1b[19~"),
            "F9" => Some(b"\x1b[20~"),
            "F10" => Some(b"\x1b[21~"),
            "F11" => Some(b"\x1b[23~"),
            "F12" => Some(b"\x1b[24~"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_control_meta_navigation_and_function_keys() {
        let cases: &[(&str, &[u8])] = &[
            ("C-c", &[0x03]),
            ("C-d", &[0x04]),
            ("C-z", &[0x1a]),
            ("C-A", &[0x01]),
            ("C-Space", &[0x00]),
            ("M-x", b"\x1bx"),
            ("M-C-a", &[0x1b, 0x01]),
            ("C-M-a", &[0x1b, 0x01]),
            ("S-Up", b"\x1b[1;2A"),
            ("M-S-Up", b"\x1b\x1b[1;2A"),
            ("C-S-Up", b"\x1b[1;6A"),
            ("C-M-S-Up", b"\x1b[1;8A"),
            ("C-Up", b"\x1b[1;5A"),
            ("Escape", &[0x1b]),
            ("Enter", b"\r"),
            ("Tab", b"\t"),
            ("BTab", b"\x1b[Z"),
            ("BSpace", &[0x7f]),
            ("Space", b" "),
            ("Up", b"\x1b[A"),
            ("Down", b"\x1b[B"),
            ("Left", b"\x1b[D"),
            ("Right", b"\x1b[C"),
            ("Home", b"\x1b[H"),
            ("End", b"\x1b[F"),
            ("PgUp", b"\x1b[5~"),
            ("PgDn", b"\x1b[6~"),
            ("DC", b"\x1b[3~"),
            ("IC", b"\x1b[2~"),
            ("F1", b"\x1bOP"),
            ("F4", b"\x1bOS"),
            ("F5", b"\x1b[15~"),
            ("F12", b"\x1b[24~"),
        ];
        for (input, expected) in cases {
            assert_eq!(
                TmuxKeyToken(input).translate().as_deref(),
                Ok(*expected),
                "key {input}"
            );
        }
    }

    #[test]
    fn literal_and_hex_modes_and_unknown_key_errors() {
        let tokens = vec!["echo hi".to_string(), "Enter".to_string()];
        assert_eq!(
            Vec::<u8>::try_from(SendKeysInput {
                tokens: &tokens,
                literal: false,
                hex: false,
            })
            .unwrap(),
            b"echo hi\r"
        );
        let ctrl_c = vec!["C-c".to_string()];
        assert_eq!(
            Vec::<u8>::try_from(SendKeysInput {
                tokens: &ctrl_c,
                literal: true,
                hex: false,
            })
            .unwrap(),
            b"C-c"
        );
        let hex = vec!["1b 5b 41".to_string(), "0x03".to_string()];
        assert_eq!(
            Vec::<u8>::try_from(SendKeysInput {
                tokens: &hex,
                literal: false,
                hex: true,
            })
            .unwrap(),
            vec![0x1b, 0x5b, 0x41, 0x03]
        );
        for (input, literal, hex_mode) in [
            ("C-bogus", false, false),
            ("M-bogus", false, false),
            ("F99", false, false),
            ("zz", false, true),
            ("03", true, true),
        ] {
            let list = vec![input.to_string()];
            assert!(
                Vec::<u8>::try_from(SendKeysInput {
                    tokens: &list,
                    literal,
                    hex: hex_mode,
                })
                .is_err()
            );
        }
        let repeated = format!("C-{}a", "M-".repeat(10_000));
        assert!(TmuxKeyToken(&repeated).translate().is_err());
    }
}
