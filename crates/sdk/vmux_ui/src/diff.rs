#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffTone {
    Added,
    Modified,
    Deleted,
    Staged,
}

impl DiffTone {
    pub const fn sign(self) -> &'static str {
        match self {
            Self::Added => "+",
            Self::Modified | Self::Staged => "~",
            Self::Deleted => "-",
        }
    }

    pub const fn text_class(self) -> &'static str {
        match self {
            Self::Added => "text-success",
            Self::Modified => "text-warning",
            Self::Deleted => "text-destructive",
            Self::Staged => "text-warning/80",
        }
    }

    pub const fn row_class(self) -> &'static str {
        match self {
            Self::Added => "bg-success/[0.06] hover:bg-success/[0.10]",
            Self::Modified => "bg-warning/[0.06] hover:bg-warning/[0.10]",
            Self::Deleted => "bg-destructive/[0.06] hover:bg-destructive/[0.10]",
            Self::Staged => "bg-warning/[0.035] hover:bg-warning/[0.07]",
        }
    }

    pub const fn marker_class(self) -> &'static str {
        match self {
            Self::Added => "bg-success",
            Self::Modified | Self::Staged => "bg-warning",
            Self::Deleted => "bg-destructive",
        }
    }
}
