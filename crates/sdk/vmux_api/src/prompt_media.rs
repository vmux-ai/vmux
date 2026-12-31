use std::str;

pub use crate::media::{PromptComposerAttachment, PromptMediaOption};

#[vmux_api::contract(Default, Eq)]
pub struct ChatAttachment {
    pub path: String,
    pub name: String,
    pub mime_type: String,
    pub size: u64,
    #[serde(default)]
    pub preview_data_url: String,
    #[serde(default)]
    pub media_url: String,
}

pub type ChatSubmitAttachment = crate::protocol::AgentAttachment;

impl From<&ChatAttachment> for ChatSubmitAttachment {
    fn from(attachment: &ChatAttachment) -> Self {
        Self {
            path: attachment.path.clone(),
            name: attachment.name.clone(),
            mime_type: attachment.mime_type.clone(),
            size: attachment.size,
        }
    }
}

impl From<&crate::protocol::AgentAttachment> for ChatAttachment {
    fn from(attachment: &crate::protocol::AgentAttachment) -> Self {
        Self {
            path: attachment.path.clone(),
            name: attachment.name.clone(),
            mime_type: attachment.mime_type.clone(),
            size: attachment.size,
            preview_data_url: String::new(),
            media_url: String::new(),
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatAttachments {
    pub attachments: Vec<ChatAttachment>,
}

impl From<(Vec<ChatAttachment>, &ChatAttachments)> for ChatAttachments {
    fn from((mut current, incoming): (Vec<ChatAttachment>, &ChatAttachments)) -> Self {
        for attachment in &incoming.attachments {
            if let Some(existing) = current
                .iter_mut()
                .find(|existing| existing.path == attachment.path)
            {
                let mut replacement = attachment.clone();
                if replacement.preview_data_url.is_empty()
                    && replacement.name == existing.name
                    && replacement.mime_type == existing.mime_type
                    && replacement.size == existing.size
                {
                    replacement
                        .preview_data_url
                        .clone_from(&existing.preview_data_url);
                }
                if replacement.media_url.is_empty()
                    && replacement.name == existing.name
                    && replacement.mime_type == existing.mime_type
                    && replacement.size == existing.size
                {
                    replacement.media_url.clone_from(&existing.media_url);
                }
                *existing = replacement;
            } else {
                current.push(attachment.clone());
            }
        }
        Self {
            attachments: current,
        }
    }
}

struct FileUrlToken<'a>(&'a str);

impl TryFrom<FileUrlToken<'_>> for String {
    type Error = ();

    fn try_from(token: FileUrlToken<'_>) -> Result<Self, Self::Error> {
        let url = url::Url::parse(token.0).map_err(|_| ())?;
        if url.scheme() != "file" || !matches!(url.host_str(), None | Some("") | Some("localhost"))
        {
            return Err(());
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Ok(path) = url.to_file_path() {
            return Ok(path.to_string_lossy().into_owned());
        }
        let raw = url.path().as_bytes();
        let mut decoded = Vec::with_capacity(raw.len());
        let mut idx = 0;
        while idx < raw.len() {
            if raw[idx] == b'%'
                && let Some(hex) = raw.get(idx + 1..idx + 3)
                && let Ok(text) = str::from_utf8(hex)
                && let Ok(byte) = u8::from_str_radix(text, 16)
            {
                decoded.push(byte);
                idx += 3;
            } else {
                decoded.push(raw[idx]);
                idx += 1;
            }
        }
        Ok(String::from_utf8_lossy(&decoded).into_owned())
    }
}

pub struct PromptMediaPaths<'a>(pub &'a str);

impl From<PromptMediaPaths<'_>> for Vec<String> {
    fn from(input: PromptMediaPaths<'_>) -> Self {
        let text = input.0;
        let mut paths = Self::new();
        let mut chars = text.char_indices().peekable();
        while let Some((start, character)) = chars.next() {
            let before = text.get(..start).unwrap_or("");
            let boundary = start == 0 || before.ends_with([' ', '\n', '\t', '"', '\'', '`', '(']);
            if !boundary
                || !(matches!(character, '/' | '~')
                    || text.get(start..).is_some_and(|s| s.starts_with("file://")))
            {
                continue;
            }
            let quoted = before.chars().next_back().filter(|c| "\"'`".contains(*c));
            let mut token = String::from(character);
            while let Some(&(_, next)) = chars.peek() {
                if quoted == Some(next)
                    || (quoted.is_none() && (next.is_whitespace() || "\"'`)".contains(next)))
                {
                    break;
                }
                chars.next();
                if next != '\\' {
                    token.push(next);
                } else if let Some((_, escaped)) = chars.next() {
                    token.push(escaped);
                }
            }
            let path = if !token.starts_with("file://") {
                token
            } else if let Ok(path) = String::try_from(FileUrlToken(&token)) {
                path
            } else {
                continue;
            };
            if crate::media::MediaKind::try_from(path.as_str()).ok()
                == Some(crate::media::MediaKind::Video)
                && !paths.contains(&path)
            {
                paths.push(path);
            }
        }
        paths
    }
}

pub struct PromptVideoAppend<'a>(pub PromptMediaPaths<'a>, pub &'a mut Vec<ChatAttachment>);

impl From<PromptVideoAppend<'_>> for () {
    fn from(input: PromptVideoAppend<'_>) -> Self {
        let PromptVideoAppend(paths, attachments) = input;
        for path in Vec::<String>::from(paths) {
            if !attachments.iter().any(|attachment| attachment.path == path) {
                attachments.push(ChatAttachment {
                    name: path.rsplit('/').next().unwrap_or(&path).to_string(),
                    mime_type: Option::<&str>::from(crate::media::MediaPath(&path))
                        .unwrap_or("")
                        .into(),
                    path,
                    ..Default::default()
                });
            }
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct ChatMediaEntry {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub mime_type: String,
    pub is_dir: bool,
    pub preview_data_url: String,
}

impl From<&crate::session::RemoteMediaEntry> for ChatMediaEntry {
    fn from(entry: &crate::session::RemoteMediaEntry) -> Self {
        Self {
            path: entry.path.clone(),
            name: entry.name.clone(),
            parent: entry.parent.clone(),
            mime_type: entry.mime_type.clone(),
            is_dir: entry.is_dir,
            preview_data_url: entry.preview_data_url.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ChatMediaReference<'a>(pub &'a ChatMediaEntry);

impl From<ChatMediaReference<'_>> for String {
    fn from(input: ChatMediaReference<'_>) -> Self {
        let entry = input.0;
        let encode = |value: &str| value.replace('%', "%25").replace(' ', "%20");
        if entry.parent.is_empty() {
            return encode(&entry.name);
        }
        if entry.parent == "~" {
            return format!("~/{name}", name = encode(&entry.name));
        }
        format!(
            "{parent}/{name}",
            parent = encode(&entry.parent),
            name = encode(&entry.name)
        )
    }
}

impl From<&ChatMediaEntry> for String {
    fn from(entry: &ChatMediaEntry) -> Self {
        if entry.parent.is_empty() {
            return entry.name.clone();
        }
        if entry.parent == "~" {
            return format!("~/{}", entry.name);
        }
        format!("{}/{}", entry.parent.trim_end_matches('/'), entry.name)
    }
}

#[vmux_api::contract(Default)]
pub struct ChatMediaEntries {
    pub request_id: u64,
    pub query: String,
    pub entries: Vec<ChatMediaEntry>,
}

#[vmux_api::ui_event]
pub struct ChatPickFiles;

#[vmux_api::ui_event]
pub struct ChatPasteMedia;

#[vmux_api::ui_event(Default)]
pub struct ChatMediaListRequest {
    pub request_id: u64,
    pub query: String,
}

#[vmux_api::ui_event(Default)]
pub struct ChatAttachPaths {
    pub paths: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InlineMediaQuery<'a> {
    pub start: usize,
    pub query: &'a str,
}

impl<'a> TryFrom<&'a str> for InlineMediaQuery<'a> {
    type Error = ();

    fn try_from(draft: &'a str) -> Result<Self, Self::Error> {
        draft
            .rmatch_indices('@')
            .find_map(|(start, _)| {
                let boundary = start == 0
                    || draft
                        .get(..start)
                        .and_then(|s| s.chars().next_back())
                        .is_some_and(char::is_whitespace);
                let query = draft.get(start + 1..)?;
                (boundary && !query.chars().any(char::is_whitespace))
                    .then_some(Self { start, query })
            })
            .ok_or(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct InlineMediaReplacement<'a>(pub InlineMediaQuery<'a>, pub &'a str, pub &'a str);

impl From<InlineMediaReplacement<'_>> for String {
    fn from(input: InlineMediaReplacement<'_>) -> Self {
        let InlineMediaReplacement(query, draft, replacement) = input;
        let prefix_end = draft.floor_char_boundary(query.start.min(draft.len()));
        let mut value = Self::with_capacity(draft.len() + replacement.len());
        value.push_str(draft.get(..prefix_end).unwrap_or_default());
        value.push_str(replacement);
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_video_paths_handle_shell_escapes_quotes_and_file_urls() {
        let text = r#"animate /Users/test/Screen\ Recording\ 2026-11-10.mov and \"unrelated\" '/tmp/a clip.webm' ~/Movies/clip.mp4 file:///tmp/second%20clip.mov https://example.com/remote.mov"#;
        assert_eq!(
            Vec::<String>::from(PromptMediaPaths(text)),
            vec![
                "/Users/test/Screen Recording 2026-11-10.mov",
                "/tmp/a clip.webm",
                "~/Movies/clip.mp4",
                "/tmp/second clip.mov",
            ]
        );
        let mut attachments = vec![ChatAttachment {
            path: "/tmp/a clip.webm".into(),
            ..Default::default()
        }];
        let () = PromptVideoAppend(
            PromptMediaPaths("'/tmp/a clip.webm' /tmp/b.mov /tmp/b.mov"),
            &mut attachments,
        )
        .into();
        assert_eq!(attachments.len(), 2);
        assert_eq!(attachments[1].path, "/tmp/b.mov");
    }

    #[test]
    fn remote_file_url_authorities_are_rejected() {
        assert!(String::try_from(FileUrlToken("file://other-host/tmp/clip.mp4")).is_err());
        assert!(
            Vec::<String>::from(PromptMediaPaths("watch file://other-host/tmp/clip.mp4"))
                .is_empty()
        );
        assert_eq!(
            Vec::<String>::from(PromptMediaPaths(
                "watch file://localhost/tmp/local%20clip.mp4"
            )),
            vec!["/tmp/local clip.mp4"]
        );
    }

    #[test]
    fn inline_media_query_requires_a_token_boundary_and_open_tail() {
        assert_eq!(
            InlineMediaQuery::try_from("inspect @Pictures/scr").ok(),
            Some(InlineMediaQuery {
                start: 8,
                query: "Pictures/scr",
            })
        );
        assert_eq!(
            InlineMediaQuery::try_from("@").ok(),
            Some(InlineMediaQuery {
                start: 0,
                query: "",
            })
        );
        assert_eq!(InlineMediaQuery::try_from("mail@example.com").ok(), None);
        assert_eq!(
            InlineMediaQuery::try_from("inspect @image.png next").ok(),
            None
        );
    }

    #[test]
    fn inline_media_replacement_preserves_prompt_prefix() {
        let draft = "inspect @Pictures/scr";
        let query = InlineMediaQuery::try_from(draft).unwrap();
        assert_eq!(
            String::from(InlineMediaReplacement(query, draft, "@Pictures/photo.png ")),
            "inspect @Pictures/photo.png "
        );
        assert_eq!(
            String::from(InlineMediaReplacement(query, draft, "")),
            "inspect "
        );
        assert_eq!(
            String::from(InlineMediaReplacement(
                InlineMediaQuery {
                    start: 2,
                    query: ""
                },
                "日本語テスト",
                "@img.png",
            )),
            "@img.png"
        );
        assert_eq!(
            String::from(InlineMediaReplacement(
                InlineMediaQuery {
                    start: 2,
                    query: ""
                },
                "🔥test",
                "@img.png",
            )),
            "@img.png"
        );
        assert_eq!(
            String::from(InlineMediaReplacement(
                InlineMediaQuery {
                    start: 99,
                    query: ""
                },
                "日本語",
                "@img.png",
            )),
            "日本語@img.png"
        );
        let jp_draft = "確認 @画像.png";
        assert_eq!(
            String::from(InlineMediaReplacement(
                InlineMediaQuery::try_from(jp_draft).unwrap(),
                jp_draft,
                "",
            )),
            "確認 "
        );
    }

    #[test]
    fn submit_attachment_drops_render_only_preview_data() {
        let first = ChatAttachment {
            path: "/tmp/one.png".into(),
            name: "one.png".into(),
            mime_type: "image/png".into(),
            size: 1,
            preview_data_url: "data:image/png;base64,preview".into(),
            media_url: "http://127.0.0.1:12345/render-only".into(),
        };
        let submitted = ChatSubmitAttachment::from(&first);

        assert_eq!(submitted.path, first.path);
        assert_eq!(submitted.name, first.name);
        assert_eq!(submitted.mime_type, first.mime_type);
        assert_eq!(submitted.size, first.size);
        let payload = serde_json::to_value(&submitted).unwrap();
        assert!(payload.get("preview_data_url").is_none());
        assert!(payload.get("media_url").is_none());
    }

    #[test]
    fn media_entry_paths_include_the_name() {
        let entry = ChatMediaEntry {
            name: "Accessibility".into(),
            parent: "~/Library".into(),
            ..Default::default()
        };
        assert_eq!(String::from(&entry), "~/Library/Accessibility");

        let root = ChatMediaEntry {
            name: "Pictures".into(),
            parent: "~".into(),
            ..Default::default()
        };
        assert_eq!(String::from(&root), "~/Pictures");
    }

    #[test]
    fn attachment_batches_preserve_loaded_previews() {
        let first = ChatAttachment {
            path: "/tmp/one.png".into(),
            name: "one.png".into(),
            mime_type: "image/png".into(),
            size: 1,
            preview_data_url: "data:image/png;base64,preview".into(),
            media_url: String::new(),
        };
        let refreshed = ChatAttachment {
            preview_data_url: String::new(),
            ..first.clone()
        };
        let mut current = vec![first.clone()];

        let merged = ChatAttachments::from((
            current.clone(),
            &ChatAttachments {
                attachments: vec![refreshed],
            },
        ));
        assert_eq!(merged.attachments, current);
        current = merged.attachments;
        assert_eq!(current[0].preview_data_url, first.preview_data_url);

        let merged = ChatAttachments::from((
            current.clone(),
            &ChatAttachments {
                attachments: vec![ChatAttachment {
                    size: 3,
                    preview_data_url: String::new(),
                    ..first
                }],
            },
        ));
        assert_ne!(merged.attachments, current);
        current = merged.attachments;
        assert_eq!(current[0].size, 3);
        assert!(current[0].preview_data_url.is_empty());
    }
}
