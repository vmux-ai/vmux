#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingSpan {
    pub level: u8,
    pub title: String,
    pub line_start: usize,
    pub line_end: usize,
}

pub fn parse_outline(text: &str) -> Vec<HeadingSpan> {
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    let mut headings: Vec<(u8, String, usize)> = Vec::new();
    let mut index = skip_frontmatter(&lines);
    let mut in_fence = false;
    while index < total {
        let trimmed = lines[index].trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            index += 1;
            continue;
        }
        if !in_fence && let Some((level, title)) = parse_heading_line(trimmed) {
            headings.push((level, title, index + 1));
        }
        index += 1;
    }
    let mut spans = Vec::with_capacity(headings.len());
    for (i, (level, title, line_start)) in headings.iter().enumerate() {
        let mut line_end = total;
        for (next_level, _, next_start) in &headings[i + 1..] {
            if *next_level <= *level {
                line_end = next_start.saturating_sub(1);
                break;
            }
        }
        spans.push(HeadingSpan {
            level: *level,
            title: title.clone(),
            line_start: *line_start,
            line_end: line_end.max(*line_start),
        });
    }
    spans
}

pub fn extract_tags_and_summary(text: &str) -> (Vec<String>, String) {
    let lines: Vec<&str> = text.lines().collect();
    let mut tags = Vec::new();
    for property in crate::MarkdownMetadata::parse(text).properties {
        if property.kind != vmux_api::knowledge::KnowledgePropertyKind::Tags {
            continue;
        }
        for raw in property.values {
            let tag = raw.trim().trim_matches(['"', '\'', '#']);
            if !tag.is_empty() && !tags.iter().any(|existing| existing == tag) {
                tags.push(tag.to_owned());
            }
        }
    }
    let body_start = skip_frontmatter(&lines);
    let mut summary = String::new();
    let mut in_fence = false;
    for line in &lines[body_start..] {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || trimmed.is_empty() || parse_heading_line(trimmed).is_some() {
            continue;
        }
        let cleaned = trimmed.trim_start_matches(['-', '*', '>', ' ']).trim();
        if !cleaned.is_empty() {
            summary = truncate_chars(cleaned, 120);
            break;
        }
    }
    (tags, summary)
}

pub fn find_section_range(text: &str, section: &str) -> Option<(usize, usize)> {
    let needle = normalize_key(section);
    if needle.is_empty() {
        return None;
    }
    for span in parse_outline(text) {
        if normalize_key(&span.title) == needle {
            return Some((span.line_start, span.line_end));
        }
    }
    None
}

pub fn apply_patch(
    existing: &str,
    section: Option<&str>,
    content: &str,
    replace_section: bool,
) -> String {
    let content = content.trim();
    let Some(section_name) = section.map(str::trim).filter(|value| !value.is_empty()) else {
        let mut out = existing.trim_end().to_owned();
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(content);
        out.push('\n');
        return out;
    };
    let lines: Vec<&str> = existing.lines().collect();
    if let Some((start, end)) = find_section_range(existing, section_name) {
        let start_idx = start.saturating_sub(1);
        let end_idx = end.min(lines.len());
        let mut out = Vec::new();
        if replace_section {
            out.extend(lines[..=start_idx].iter().map(|line| (*line).to_owned()));
            out.push(String::new());
            out.push(content.to_owned());
        } else {
            let mut end_trimmed = end_idx;
            while end_trimmed > start_idx + 1 && lines[end_trimmed - 1].trim().is_empty() {
                end_trimmed -= 1;
            }
            out.extend(lines[..end_trimmed].iter().map(|line| (*line).to_owned()));
            out.push(String::new());
            out.push(content.to_owned());
        }
        if end_idx < lines.len() {
            out.push(String::new());
            out.extend(lines[end_idx..].iter().map(|line| (*line).to_owned()));
        }
        let mut joined = out.join("\n");
        joined.push('\n');
        return joined;
    }
    let mut out = existing.trim_end().to_owned();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str("## ");
    out.push_str(section_name);
    out.push_str("\n\n");
    out.push_str(content);
    out.push('\n');
    out
}

fn skip_frontmatter(lines: &[&str]) -> usize {
    if lines.first().map(|line| line.trim()) != Some("---") {
        return 0;
    }
    for (idx, line) in lines.iter().enumerate().skip(1) {
        if line.trim() == "---" {
            return idx + 1;
        }
    }
    0
}

fn parse_heading_line(trimmed: &str) -> Option<(u8, String)> {
    let hashes = trimmed.bytes().take_while(|byte| *byte == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = trimmed.get(hashes..)?;
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let title = rest.trim().trim_end_matches('#').trim();
    if title.is_empty() {
        return None;
    }
    Some((hashes as u8, title.to_owned()))
}

fn normalize_key(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_end_matches('-').to_owned()
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut result: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    result.push('…');
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "---\ntitle: \"Shopping Preferences\"\ntags: [audio, travel]\n---\n\nPersonal buying guardrails.\n\n## Audio\n\nPrefer USB-C and multipoint.\n```sh\n# not a heading\n```\n\n### Budget\n\nUnder 300 EUR.\n\n## Travel\n\nCarry-on only.\n";

    #[test]
    fn parses_outline_and_extracts_tags_and_summary() {
        let outline = parse_outline(SAMPLE);
        assert_eq!(outline.len(), 3);
        assert_eq!(outline[0].title, "Audio");
        assert_eq!(outline[0].level, 2);
        assert_eq!(outline[0].line_start, 8);
        assert_eq!(outline[0].line_end, 18);
        assert_eq!(outline[1].title, "Budget");
        assert_eq!(outline[1].level, 3);
        assert_eq!(outline[2].title, "Travel");
        assert_eq!(outline[2].line_start, 19);

        let (tags, summary) = extract_tags_and_summary(SAMPLE);
        assert_eq!(tags, vec!["audio", "travel"]);
        assert_eq!(summary, "Personal buying guardrails.");
    }

    #[test]
    fn finds_section_and_applies_incremental_patches() {
        assert_eq!(find_section_range(SAMPLE, "audio"), Some((8, 18)));
        assert_eq!(find_section_range(SAMPLE, "Travel"), Some((19, 21)));
        assert_eq!(find_section_range(SAMPLE, "missing"), None);

        let appended = apply_patch(SAMPLE, Some("Travel"), "Prefer morning flights.", false);
        assert!(appended.contains("Carry-on only."));
        assert!(appended.contains("Prefer morning flights."));

        let replaced = apply_patch(SAMPLE, Some("Travel"), "Direct flights only.", true);
        assert!(!replaced.contains("Carry-on only."));
        assert!(replaced.contains("Direct flights only."));

        let created = apply_patch(SAMPLE, Some("Keyboards"), "Split ergonomic.", true);
        assert!(created.contains("## Keyboards\n\nSplit ergonomic.\n"));
    }

    #[test]
    fn extracts_multiline_yaml_tags_and_deduplicates() {
        let note = "---\ntitle: \"Architecture\"\ntags:\n  - \"rust\"\n  - \"#bevy\"\n  - rust\n---\n\nDesign overview.\n";
        let (tags, summary) = extract_tags_and_summary(note);
        assert_eq!(tags, vec!["rust", "bevy"]);
        assert_eq!(summary, "Design overview.");
    }
}
