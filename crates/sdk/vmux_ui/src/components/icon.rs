use std::fmt;

use dioxus::prelude::*;

#[derive(Copy, Clone, PartialEq, Eq)]
pub struct ViewBox {
    pub min_x: u16,
    pub min_y: u16,
    pub width: u16,
    pub height: u16,
}

impl ViewBox {
    pub fn new(min_x: u16, min_y: u16, width: u16, height: u16) -> Self {
        Self {
            min_x,
            min_y,
            width,
            height,
        }
    }
}

impl fmt::Display for ViewBox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} {} {}",
            self.min_x, self.min_y, self.width, self.height
        )
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Default)]
pub enum LineCap {
    Butt,
    #[default]
    Round,
    Square,
}

impl LineCap {
    fn as_attr(self) -> &'static str {
        match self {
            Self::Butt => "butt",
            Self::Round => "round",
            Self::Square => "square",
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Default)]
pub enum LineJoin {
    Arcs,
    Bevel,
    Miter,
    MiterClip,
    #[default]
    Round,
}

impl LineJoin {
    fn as_attr(self) -> &'static str {
        match self {
            Self::Arcs => "arcs",
            Self::Bevel => "bevel",
            Self::Miter => "miter",
            Self::MiterClip => "miter-clip",
            Self::Round => "round",
        }
    }
}

#[derive(Props, Clone, PartialEq)]
pub struct IconProps {
    #[props(default = ViewBox::new(0, 0, 24, 24))]
    pub view_box: ViewBox,
    #[props(default = 2.0)]
    pub stroke_width: f64,
    #[props(default)]
    pub stroke_line_cap: LineCap,
    #[props(default)]
    pub stroke_line_join: LineJoin,
    #[props(default = "currentColor")]
    pub stroke: &'static str,
    #[props(default = "none")]
    pub fill: &'static str,
    #[props(extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[component]
pub fn Icon(props: IconProps) -> Element {
    rsx! {
        svg {
            xmlns: "http://www.w3.org/2000/svg",
            view_box: "{props.view_box}",
            fill: "{props.fill}",
            stroke: "{props.stroke}",
            stroke_width: "{props.stroke_width}",
            stroke_linecap: props.stroke_line_cap.as_attr(),
            stroke_linejoin: props.stroke_line_join.as_attr(),
            ..props.attributes,
            {props.children}
        }
    }
}
