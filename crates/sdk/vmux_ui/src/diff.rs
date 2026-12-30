#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffTone {
    Added,
    Modified,
    Deleted,
    Staged,
}

impl AsRef<str> for DiffTone {
    fn as_ref(&self) -> &str {
        match self {
            Self::Added => "+",
            Self::Modified | Self::Staged => "~",
            Self::Deleted => "-",
        }
    }
}
