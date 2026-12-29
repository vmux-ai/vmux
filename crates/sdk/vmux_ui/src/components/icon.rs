use std::fmt;

use dioxus::prelude::*;

#[derive(Copy, Clone, PartialEq, Eq)]
pub struct ViewBox {
    pub min_x: u16,
    pub min_y: u16,
    pub width: u16,
    pub height: u16,
}

impl Default for ViewBox {
    fn default() -> Self {
        Self {
            min_x: 0,
            min_y: 0,
            width: 24,
            height: 24,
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

#[derive(Copy, Clone, PartialEq, Eq, Default)]
pub enum LineJoin {
    Arcs,
    Bevel,
    Miter,
    MiterClip,
    #[default]
    Round,
}

#[derive(Props, Clone, PartialEq)]
pub struct IconProps {
    #[props(default)]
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
    let line_cap = match props.stroke_line_cap {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Square => "square",
    };
    let line_join = match props.stroke_line_join {
        LineJoin::Arcs => "arcs",
        LineJoin::Bevel => "bevel",
        LineJoin::Miter => "miter",
        LineJoin::MiterClip => "miter-clip",
        LineJoin::Round => "round",
    };
    rsx! {
        svg {
            xmlns: "http://www.w3.org/2000/svg",
            view_box: "{props.view_box}",
            fill: "{props.fill}",
            stroke: "{props.stroke}",
            stroke_width: "{props.stroke_width}",
            stroke_linecap: line_cap,
            stroke_linejoin: line_join,
            ..props.attributes,
            {props.children}
        }
    }
}
