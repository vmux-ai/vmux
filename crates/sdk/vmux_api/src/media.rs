#[vmux_api::contract(Copy, Eq)]
pub enum MediaKind {
    Image,
    Video,
    Audio,
    Pdf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaPath<'a>(pub &'a str);

impl TryFrom<&str> for MediaKind {
    type Error = ();

    fn try_from(path: &str) -> Result<Self, Self::Error> {
        match String::from(PathExtension(path)).as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "ico" | "svg" => {
                Ok(Self::Image)
            }
            "mp4" | "m4v" | "mov" | "webm" | "ogv" => Ok(Self::Video),
            "mp3" | "m4a" | "aac" | "wav" | "flac" | "ogg" | "opus" => Ok(Self::Audio),
            "pdf" => Ok(Self::Pdf),
            _ => Err(()),
        }
    }
}

impl From<MediaPath<'_>> for Option<&'static str> {
    fn from(path: MediaPath<'_>) -> Self {
        Some(match String::from(PathExtension(path.0)).as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "avif" => "image/avif",
            "bmp" => "image/bmp",
            "ico" => "image/x-icon",
            "svg" => "image/svg+xml",
            "mp4" | "m4v" | "mov" => "video/mp4",
            "webm" => "video/webm",
            "ogv" => "video/ogg",
            "mp3" => "audio/mpeg",
            "m4a" | "aac" => "audio/mp4",
            "wav" => "audio/wav",
            "flac" => "audio/flac",
            "ogg" | "opus" => "audio/ogg",
            "pdf" => "application/pdf",
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypedMediaPath<'a>(pub MediaKind, pub &'a str);

impl From<TypedMediaPath<'_>> for Option<&'static str> {
    fn from(input: TypedMediaPath<'_>) -> Self {
        let TypedMediaPath(kind, path) = input;
        if MediaKind::try_from(path).ok() == Some(kind) {
            Self::from(MediaPath(path))
        } else {
            None
        }
    }
}

impl From<MediaPath<'_>> for &'static str {
    fn from(path: MediaPath<'_>) -> Self {
        if let Some(mime) = Option::<Self>::from(path) {
            return mime;
        }
        match String::from(PathExtension(path.0)).as_str() {
            "tif" | "tiff" => "image/tiff",
            "heic" | "heif" => "image/heic",
            "json" => "application/json",
            "csv" => "text/csv",
            "html" | "htm" => "text/html",
            "md" | "markdown" => "text/markdown",
            "txt" | "rs" | "toml" | "ron" | "yaml" | "yml" | "js" | "ts" | "tsx" | "jsx"
            | "css" | "sh" | "zsh" | "bash" | "py" | "go" | "c" | "h" | "cc" | "cpp" | "hpp"
            | "java" | "kt" | "swift" => "text/plain",
            "zip" => "application/zip",
            "gz" => "application/gzip",
            "tar" => "application/x-tar",
            _ => "application/octet-stream",
        }
    }
}

struct PathExtension<'a>(&'a str);

impl From<PathExtension<'_>> for String {
    fn from(input: PathExtension<'_>) -> Self {
        let name = input.0.rsplit(['/', '\\']).next().unwrap_or(input.0);
        match name.rsplit_once('.') {
            Some((_, extension)) if !extension.is_empty() => extension.to_ascii_lowercase(),
            _ => Self::new(),
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct PromptMediaOption {
    pub key: String,
    pub name: String,
    pub display_path: String,
    pub preview_data_url: String,
    pub label: String,
    pub is_dir: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct PromptComposerAttachment {
    pub key: String,
    pub name: String,
    pub label: String,
    pub preview_data_url: String,
    pub remove_index: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_each_kind() {
        assert_eq!(
            MediaKind::try_from("/a/b/c.PNG").ok(),
            Some(MediaKind::Image)
        );
        assert_eq!(MediaKind::try_from("x.svg").ok(), Some(MediaKind::Image));
        assert_eq!(MediaKind::try_from("clip.mp4").ok(), Some(MediaKind::Video));
        assert_eq!(MediaKind::try_from("v.MOV").ok(), Some(MediaKind::Video));
        assert_eq!(
            MediaKind::try_from("song.flac").ok(),
            Some(MediaKind::Audio)
        );
        assert_eq!(MediaKind::try_from("doc.pdf").ok(), Some(MediaKind::Pdf));
        assert_eq!(MediaKind::try_from("main.rs").ok(), None);
        assert_eq!(MediaKind::try_from("no_ext").ok(), None);
    }

    #[test]
    fn mime_matches_kind() {
        assert_eq!(
            Option::<&str>::from(MediaPath("a.webp")),
            Some("image/webp")
        );
        assert_eq!(Option::<&str>::from(MediaPath("a.mp4")), Some("video/mp4"));
        assert_eq!(Option::<&str>::from(MediaPath("a.mp3")), Some("audio/mpeg"));
        assert_eq!(
            Option::<&str>::from(MediaPath("a.pdf")),
            Some("application/pdf")
        );
        assert_eq!(Option::<&str>::from(MediaPath("a.rs")), None);
    }

    #[test]
    fn image_mime_excludes_non_images() {
        assert_eq!(
            Option::<&str>::from(TypedMediaPath(MediaKind::Image, "a.png")),
            Some("image/png")
        );
        assert_eq!(
            Option::<&str>::from(TypedMediaPath(MediaKind::Image, "a.mp4")),
            None
        );
        assert_eq!(
            Option::<&str>::from(TypedMediaPath(MediaKind::Image, "a.pdf")),
            None
        );
    }

    #[test]
    fn attachment_mime_covers_media_documents_and_source_fallbacks() {
        assert_eq!(<&str>::from(MediaPath("photo.PNG")), "image/png");
        assert_eq!(<&str>::from(MediaPath("shot.heic")), "image/heic");
        assert_eq!(<&str>::from(MediaPath("shot.heif")), "image/heic");
        assert_eq!(<&str>::from(MediaPath("scan.tiff")), "image/tiff");
        assert_eq!(<&str>::from(MediaPath("README.markdown")), "text/markdown");
        assert_eq!(<&str>::from(MediaPath("lib.rs")), "text/plain");
        assert_eq!(<&str>::from(MediaPath("data.json")), "application/json");
        assert_eq!(<&str>::from(MediaPath("archive.tar")), "application/x-tar");
        assert_eq!(
            <&str>::from(MediaPath("blob.unknown")),
            "application/octet-stream"
        );
    }
}
