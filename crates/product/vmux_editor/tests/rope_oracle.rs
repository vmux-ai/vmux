use vmux_editor::rope::{
    ByteLen, ByteToChar, ByteToLine, CharAt, CharLen, CharToByte, CharToLine, LineCount, LineSlice,
    LineToByte, LineToChar, Rope, RopeChars, RopeChunks, RopeInsert, RopeRemove, RopeSlice,
};

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn range(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() as usize) % bound
    }
}

struct Oracle(String);

impl Oracle {
    fn new(text: &str) -> Self {
        Self(text.to_owned())
    }

    fn len_bytes(&self) -> usize {
        self.0.len()
    }

    fn len_chars(&self) -> usize {
        self.0.chars().count()
    }

    fn line_starts(&self) -> Vec<(usize, usize)> {
        let mut starts = vec![(0usize, 0usize)];
        let mut char_idx = 0usize;
        let mut iter = self.0.char_indices().peekable();
        while let Some((byte_idx, ch)) = iter.next() {
            char_idx += 1;
            let mut next_byte = byte_idx + ch.len_utf8();
            if ch == '\n' {
                starts.push((next_byte, char_idx));
            } else if ch == '\r' {
                if iter.peek().is_some_and(|(_, next)| *next == '\n') {
                    let _ = iter.next();
                    char_idx += 1;
                    next_byte += 1;
                }
                starts.push((next_byte, char_idx));
            }
        }
        starts
    }

    fn len_lines(&self) -> usize {
        self.line_starts().len()
    }

    fn line_to_byte(&self, line: usize) -> usize {
        let starts = self.line_starts();
        starts.get(line).map_or(self.0.len(), |(b, _)| *b)
    }

    fn line_to_char(&self, line: usize) -> usize {
        let starts = self.line_starts();
        starts.get(line).map_or(self.len_chars(), |(_, c)| *c)
    }

    fn byte_to_line(&self, byte: usize) -> usize {
        let clamped = byte.min(self.0.len());
        let starts = self.line_starts();
        let mut line = 0usize;
        for (idx, &(start_b, _)) in starts.iter().enumerate() {
            if start_b <= clamped {
                line = idx;
            } else {
                break;
            }
        }
        line
    }

    fn char_to_line(&self, ch_idx: usize) -> usize {
        let clamped = ch_idx.min(self.len_chars());
        let starts = self.line_starts();
        let mut line = 0usize;
        for (idx, &(_, start_c)) in starts.iter().enumerate() {
            if start_c <= clamped {
                line = idx;
            } else {
                break;
            }
        }
        line
    }

    fn char_to_byte(&self, ch_idx: usize) -> usize {
        self.0
            .char_indices()
            .nth(ch_idx)
            .map_or(self.0.len(), |(b, _)| b)
    }

    fn byte_to_char(&self, byte: usize) -> usize {
        let clamped = byte.min(self.0.len());
        let mut chars = 0usize;
        for (start, ch) in self.0.char_indices() {
            if start + ch.len_utf8() <= clamped {
                chars += 1;
            } else {
                break;
            }
        }
        chars
    }

    fn line(&self, line: usize) -> &str {
        let starts = self.line_starts();
        if line >= starts.len() {
            return "";
        }
        let start = starts[line].0;
        let end = starts.get(line + 1).map_or(self.0.len(), |(b, _)| *b);
        self.0.get(start..end).unwrap_or("")
    }

    fn slice(&self, start_c: usize, end_c: usize) -> &str {
        let len = self.len_chars();
        let s = start_c.min(len);
        let e = end_c.min(len).max(s);
        let sb = self.char_to_byte(s);
        let eb = self.char_to_byte(e);
        self.0.get(sb..eb).unwrap_or("")
    }

    fn insert(&mut self, char_idx: usize, text: &str) {
        let at = self.char_to_byte(char_idx.min(self.len_chars()));
        self.0.insert_str(at, text);
    }

    fn remove(&mut self, start_c: usize, end_c: usize) {
        let len = self.len_chars();
        let s = start_c.min(len);
        let e = end_c.min(len);
        if s >= e {
            return;
        }
        let sb = self.char_to_byte(s);
        let eb = self.char_to_byte(e);
        self.0.replace_range(sb..eb, "");
    }
}

fn assert_rope_matches_oracle(rope: &Rope, oracle: &Oracle, full_scan: bool, rng: &mut Rng) {
    assert_eq!(rope.to_string(), oracle.0);
    assert_eq!(rope, &oracle.0.as_str());
    assert_eq!(ByteLen::from(rope).0, oracle.len_bytes());
    assert_eq!(CharLen::from(rope).0, oracle.len_chars());
    assert_eq!(LineCount::from(rope).0, oracle.len_lines());

    let joined_chunks: String = RopeChunks::from(rope).collect();
    assert_eq!(joined_chunks, oracle.0);
    let collected_chars: String = RopeChars::from(rope).collect();
    assert_eq!(collected_chars, oracle.0);

    let total_lines = oracle.len_lines();
    let total_chars = oracle.len_chars();
    let total_bytes = oracle.len_bytes();

    if full_scan {
        for line in 0..=total_lines {
            assert_eq!(
                LineToByte::from((rope, line)).0,
                oracle.line_to_byte(line),
                "line_to_byte({line})"
            );
            assert_eq!(
                LineToChar::from((rope, line)).0,
                oracle.line_to_char(line),
                "line_to_char({line})"
            );
            let slice = LineSlice::from((rope, line)).0;
            let expected = oracle.line(line);
            assert_eq!(slice.to_string(), expected, "line({line})");
            assert_eq!(slice, expected);
            assert_eq!(ByteLen::from(slice).0, expected.len());
            assert_eq!(CharLen::from(slice).0, expected.chars().count());
        }
        for ch_idx in 0..=total_chars {
            assert_eq!(
                CharToLine::from((rope, ch_idx)).0,
                oracle.char_to_line(ch_idx),
                "char_to_line({ch_idx})"
            );
            assert_eq!(
                CharToByte::from((rope, ch_idx)).0,
                oracle.char_to_byte(ch_idx),
                "char_to_byte({ch_idx})"
            );
            assert_eq!(
                CharAt::from((rope, ch_idx)).0,
                oracle.0.chars().nth(ch_idx),
                "char_at({ch_idx})"
            );
        }
        for byte_idx in 0..=total_bytes {
            assert_eq!(
                ByteToLine::from((rope, byte_idx)).0,
                oracle.byte_to_line(byte_idx),
                "byte_to_line({byte_idx})"
            );
            assert_eq!(
                ByteToChar::from((rope, byte_idx)).0,
                oracle.byte_to_char(byte_idx),
                "byte_to_char({byte_idx})"
            );
        }
    } else {
        for _ in 0..16 {
            let line = rng.range(total_lines + 2);
            assert_eq!(LineToByte::from((rope, line)).0, oracle.line_to_byte(line));
            assert_eq!(LineToChar::from((rope, line)).0, oracle.line_to_char(line));
            assert_eq!(
                LineSlice::from((rope, line)).0.to_string(),
                oracle.line(line)
            );

            let ch_idx = rng.range(total_chars + 2);
            assert_eq!(
                CharToLine::from((rope, ch_idx)).0,
                oracle.char_to_line(ch_idx)
            );
            assert_eq!(
                CharToByte::from((rope, ch_idx)).0,
                oracle.char_to_byte(ch_idx)
            );

            let byte_idx = rng.range(total_bytes + 2);
            assert_eq!(
                ByteToLine::from((rope, byte_idx)).0,
                oracle.byte_to_line(byte_idx)
            );
            assert_eq!(
                ByteToChar::from((rope, byte_idx)).0,
                oracle.byte_to_char(byte_idx)
            );

            let a = rng.range(total_chars + 1);
            let b = rng.range(total_chars + 1);
            let (s, e) = (a.min(b), a.max(b));
            let slice = RopeSlice::from((rope, s..e));
            let expected = oracle.slice(s, e);
            assert_eq!(slice.to_string(), expected);
            assert_eq!(ByteLen::from(slice).0, expected.len());
            assert_eq!(CharLen::from(slice).0, expected.chars().count());
            let expected_lines = Oracle::new(expected).len_lines();
            assert_eq!(LineCount::from(slice).0, expected_lines);
            let slice_chunks: String = RopeChunks::from(slice).collect();
            assert_eq!(slice_chunks, expected);
            let slice_chars: String = slice.into_iter().collect();
            assert_eq!(slice_chars, expected);
        }
    }
}

fn random_fragment(rng: &mut Rng, max_tokens: usize) -> String {
    const TOKENS: &[&str] = &[
        "a",
        "z",
        " ",
        "\t",
        "\n",
        "\r",
        "\r\n",
        "é",
        "ü",
        "あ",
        "漢",
        "🦀",
        "😀",
        "日本語\r\n",
        "line\n",
        "cr\r",
        "0123456789abcdef",
    ];
    let count = rng.range(max_tokens + 1);
    let mut out = String::new();
    for _ in 0..count {
        out.push_str(TOKENS[rng.range(TOKENS.len())]);
    }
    out
}

#[test]
fn edge_cases_and_crlf_line_semantics_match_oracle() {
    let mut rng = Rng(0x1103);
    let cases = [
        "",
        "a",
        "\n",
        "\r",
        "\r\n",
        "\n\n",
        "\r\r",
        "\r\n\r\n",
        "\r\r\n\n\r",
        "hello\r\nworld\nfoo\rbar",
        "🦀\r\n😀\n日本語\r終",
        "line1\r\n\r\nline3\r\n",
    ];
    for case in cases {
        let rope = Rope::from(case);
        let oracle = Oracle::new(case);
        assert_rope_matches_oracle(&rope, &oracle, true, &mut rng);
    }
}

#[test]
fn seeded_fuzz_random_edits_match_string_oracle() {
    for seed in [1u64, 42, 1337, 0xdead_beef, 0xcafe_babe] {
        let mut rng = Rng(seed);
        let mut rope = Rope::default();
        let mut oracle = Oracle::new("");
        let mut snapshots: Vec<(Rope, String)> = Vec::new();

        for step in 0..600 {
            let op = rng.range(10);
            let len = oracle.len_chars();
            if op < 5 {
                let at = rng.range(len + 1);
                let max_tokens = if step % 37 == 0 { 160 } else { 12 };
                let text = random_fragment(&mut rng, max_tokens);
                let _ = RopeInsert::from((&mut rope, at, text.as_str()));
                oracle.insert(at, &text);
            } else if op < 8 && len > 0 {
                let a = rng.range(len + 1);
                let b = rng.range(len + 1);
                let (s, e) = (a.min(b), a.max(b));
                let _ = RopeRemove::from((&mut rope, s..e));
                oracle.remove(s, e);
            } else if op == 8 {
                let at = rng.range(len + 1);
                let crlf_tok = match rng.range(3) {
                    0 => "\r",
                    1 => "\n",
                    _ => "\r\n",
                };
                let _ = RopeInsert::from((&mut rope, at, crlf_tok));
                oracle.insert(at, crlf_tok);
            } else {
                snapshots.push((rope.clone(), oracle.0.clone()));
            }

            if step % 25 == 0 {
                let full_scan = oracle.len_bytes() <= 400;
                assert_rope_matches_oracle(&rope, &oracle, full_scan, &mut rng);
            }
        }

        assert_rope_matches_oracle(&rope, &oracle, oracle.len_bytes() <= 600, &mut rng);
        for (snap_rope, snap_text) in &snapshots {
            assert_eq!(snap_rope.to_string(), *snap_text);
            assert_eq!(*snap_rope, snap_text.as_str());
        }
    }
}

#[test]
fn large_multilevel_btree_crlf_seams_and_serde_roundtrip() {
    let mut rng = Rng(0x2026_1103);
    let mut seed_text = String::new();
    for i in 0..2000 {
        match i % 4 {
            0 => seed_text.push_str(&format!("line-{i:04}: 🦀 Rust SumTree\r\n")),
            1 => seed_text.push_str(&format!("日本語-{i:04}: あいうえお\n")),
            2 => seed_text.push_str(&format!("cr-{i:04}: café\r")),
            _ => seed_text.push_str("\r\n"),
        }
    }
    let mut rope = Rope::from(seed_text.as_str());
    let mut oracle = Oracle::new(&seed_text);
    assert!(ByteLen::from(&rope).0 > 20_000);
    assert_rope_matches_oracle(&rope, &oracle, false, &mut rng);

    for _ in 0..400 {
        let len = oracle.len_chars();
        if rng.range(2) == 0 {
            let at = rng.range(len + 1);
            let piece = match rng.range(5) {
                0 => "\r",
                1 => "\n",
                2 => "\r\n",
                3 => "x",
                _ => "🦀\r\nあ",
            };
            let _ = RopeInsert::from((&mut rope, at, piece));
            oracle.insert(at, piece);
        } else if len > 0 {
            let at = rng.range(len);
            let span = (rng.range(64) + 1).min(len - at);
            let _ = RopeRemove::from((&mut rope, at..at + span));
            oracle.remove(at, at + span);
        }
    }

    assert_rope_matches_oracle(&rope, &oracle, false, &mut rng);

    let json = serde_json::to_string(&rope).expect("serialize rope");
    let decoded: Rope = serde_json::from_str(&json).expect("deserialize rope");
    assert_eq!(decoded, rope);
    assert_eq!(decoded.to_string(), oracle.0);

    let total_chars = oracle.len_chars();
    let _ = RopeRemove::from((&mut rope, 0..total_chars));
    oracle.remove(0, total_chars);
    assert_rope_matches_oracle(&rope, &oracle, true, &mut rng);
}
