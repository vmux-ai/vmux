use crate::surface::{
    Axis, SemanticTone, SurfaceAlign, SurfaceBorder, SurfaceJustify, SurfaceRole, SurfaceSize,
    SurfaceStyle, SurfaceWrap,
};

pub(super) struct TextToneClass(pub(super) SemanticTone);

impl From<TextToneClass> for &'static str {
    fn from(TextToneClass(tone): TextToneClass) -> Self {
        match tone {
            SemanticTone::Default => "text-foreground",
            SemanticTone::Muted => "text-muted-foreground",
            SemanticTone::Primary => "text-primary",
            SemanticTone::Accent => "text-accent-foreground",
            SemanticTone::Success => "text-success",
            SemanticTone::Warning => "text-warning",
            SemanticTone::Destructive => "text-destructive",
            SemanticTone::Info => "text-info",
        }
    }
}

pub(super) struct RoleSurfaceClass(pub(super) SurfaceRole);

impl From<RoleSurfaceClass> for &'static str {
    fn from(RoleSurfaceClass(role): RoleSurfaceClass) -> Self {
        match role {
            SurfaceRole::Transparent => "",
            SurfaceRole::Canvas => "bg-background text-foreground",
            SurfaceRole::Surface => "bg-card text-card-foreground",
            SurfaceRole::Elevated => "bg-popover text-popover-foreground shadow-sm",
            SurfaceRole::Header => "bg-muted/60 text-foreground",
            SurfaceRole::Modal => "bg-popover text-popover-foreground rounded-lg shadow-lg",
            SurfaceRole::Badge => "inline-flex items-center rounded-full px-2 py-0.5 text-ui-xs",
            SurfaceRole::Input => "bg-background text-foreground border border-input rounded-md",
            SurfaceRole::Button => {
                "inline-flex items-center justify-center rounded-md px-3 py-1.5 text-ui-sm font-medium transition-colors"
            }
            SurfaceRole::Divider => "bg-border shrink-0",
        }
    }
}

pub(super) struct BorderClass(pub(super) SurfaceBorder);

impl From<BorderClass> for &'static str {
    fn from(BorderClass(border): BorderClass) -> Self {
        match border {
            SurfaceBorder::None => "",
            SurfaceBorder::Single => "border border-border",
            SurfaceBorder::Rounded => "border border-border rounded-md",
            SurfaceBorder::Double => "border-2 border-double border-border",
            SurfaceBorder::Heavy => "border-2 border-border",
        }
    }
}

pub(super) struct WrapClass(pub(super) SurfaceWrap);

impl From<WrapClass> for &'static str {
    fn from(WrapClass(wrap): WrapClass) -> Self {
        match wrap {
            SurfaceWrap::Truncate => "truncate",
            SurfaceWrap::Wrap => "whitespace-pre-wrap break-words",
            SurfaceWrap::None => "whitespace-nowrap",
        }
    }
}

pub(super) struct ViewClasses<'a>(pub(super) &'a SurfaceStyle);

impl From<ViewClasses<'_>> for String {
    fn from(ViewClasses(style): ViewClasses<'_>) -> Self {
        let mut classes = Vec::with_capacity(10);
        if style.hidden {
            classes.push("hidden");
        } else {
            classes.push("flex");
        }
        classes.push(match style.axis {
            Axis::Horizontal => "flex-row",
            Axis::Vertical => "flex-col",
        });
        classes.push(match style.align {
            SurfaceAlign::Start => "items-start",
            SurfaceAlign::Center => "items-center",
            SurfaceAlign::End => "items-end",
            SurfaceAlign::Stretch => "items-stretch",
        });
        classes.push(match style.justify {
            SurfaceJustify::Start => "justify-start",
            SurfaceJustify::Center => "justify-center",
            SurfaceJustify::End => "justify-end",
            SurfaceJustify::SpaceBetween => "justify-between",
            SurfaceJustify::SpaceAround => "justify-around",
            SurfaceJustify::SpaceEvenly => "justify-evenly",
        });
        if matches!(style.width, SurfaceSize::Fill) {
            classes.push("w-full");
        }
        if matches!(style.height, SurfaceSize::Fill) {
            classes.push("h-full");
        }
        if style.flex_grow > 0.0 {
            classes.push("flex-1");
        }
        let gap_class = match style.gap {
            0 => "",
            1 => "gap-1",
            2 => "gap-2",
            3 => "gap-3",
            4 => "gap-4",
            _ => "gap-6",
        };
        if !gap_class.is_empty() {
            classes.push(gap_class);
        }
        let max_pad = style
            .padding
            .left
            .max(style.padding.right)
            .max(style.padding.top)
            .max(style.padding.bottom);
        let pad_class = match max_pad {
            0 => "",
            1 => "p-2",
            2 => "p-3",
            3 => "p-4",
            _ => "p-6",
        };
        if !pad_class.is_empty() {
            classes.push(pad_class);
        }
        let role_class: &'static str = RoleSurfaceClass(style.role).into();
        if !role_class.is_empty() {
            classes.push(role_class);
        }
        let border_class: &'static str = BorderClass(style.border).into();
        if !border_class.is_empty() {
            classes.push(border_class);
        }
        classes.join(" ")
    }
}
