use crate::primitives::Attributes;
use dioxus::prelude::*;

#[derive(Copy, Clone, PartialEq, Default)]
#[non_exhaustive]
pub enum TextareaVariant {
    #[default]
    Default,
    Fade,
    Outline,
    Ghost,
}

impl TextareaVariant {
    pub fn class(&self) -> &'static str {
        match self {
            TextareaVariant::Default => "default",
            TextareaVariant::Fade => "fade",
            TextareaVariant::Outline => "outline",
            TextareaVariant::Ghost => "ghost",
        }
    }

    fn tw_classes(self) -> &'static str {
        match self {
            TextareaVariant::Default => {
                "w-full min-h-16 box-border resize-none appearance-none rounded-lg border border-control-border bg-control-bg px-3 py-2 font-inherit text-ui leading-relaxed text-foreground shadow-[0_1px_2px_rgba(0,0,0,0.03)] outline-none transition-[background-color,border-color,box-shadow] duration-150 ease-out placeholder:text-muted-foreground/60 hover:border-control-border-hover hover:bg-control-bg-hover focus:border-control-border-focus focus:bg-control-bg-focus focus:ring-1 focus:ring-foreground/15 aria-invalid:border-destructive/65 aria-invalid:bg-destructive/[0.04] aria-invalid:focus:border-destructive aria-invalid:focus:ring-1 aria-invalid:focus:ring-destructive/25 disabled:cursor-not-allowed disabled:opacity-45"
            }
            TextareaVariant::Fade => {
                "w-full min-h-16 box-border resize-none appearance-none rounded-lg border-0 bg-control-bg px-3 py-2 font-inherit text-ui leading-relaxed text-foreground outline-none transition-[background-color,border-color,box-shadow] duration-150 ease-out placeholder:text-muted-foreground/60 hover:bg-control-bg-hover focus:bg-control-bg-focus focus:ring-1 focus:ring-foreground/15 disabled:cursor-not-allowed disabled:opacity-45"
            }
            TextareaVariant::Outline => {
                "w-full min-h-16 box-border resize-none appearance-none rounded-lg border border-control-border bg-control-bg px-3 py-2 font-inherit text-ui leading-relaxed text-foreground outline-none transition-[background-color,border-color,box-shadow] duration-150 ease-out placeholder:text-muted-foreground/60 hover:border-control-border-hover focus:border-control-border-focus focus:ring-1 focus:ring-foreground/15 aria-invalid:border-destructive/65 aria-invalid:bg-destructive/[0.04] aria-invalid:focus:border-destructive aria-invalid:focus:ring-1 aria-invalid:focus:ring-destructive/25 disabled:cursor-not-allowed disabled:opacity-45"
            }
            TextareaVariant::Ghost => {
                "w-full min-h-16 box-border resize-none appearance-none rounded-lg border border-transparent bg-transparent px-3 py-2 font-inherit text-ui leading-relaxed text-foreground outline-none transition-[background-color,border-color,box-shadow] duration-150 ease-out placeholder:text-muted-foreground/60 hover:bg-muted/60 focus:border-control-border-focus focus:ring-1 focus:ring-foreground/15 disabled:cursor-not-allowed disabled:opacity-45"
            }
        }
    }
}

#[component]
pub fn Textarea(
    oninput: Option<EventHandler<FormEvent>>,
    onchange: Option<EventHandler<FormEvent>>,
    oninvalid: Option<EventHandler<FormEvent>>,
    onselect: Option<EventHandler<SelectionEvent>>,
    onselectionchange: Option<EventHandler<SelectionEvent>>,
    onfocus: Option<EventHandler<FocusEvent>>,
    onblur: Option<EventHandler<FocusEvent>>,
    onfocusin: Option<EventHandler<FocusEvent>>,
    onfocusout: Option<EventHandler<FocusEvent>>,
    onkeydown: Option<EventHandler<KeyboardEvent>>,
    onkeypress: Option<EventHandler<KeyboardEvent>>,
    onkeyup: Option<EventHandler<KeyboardEvent>>,
    oncompositionstart: Option<EventHandler<CompositionEvent>>,
    oncompositionupdate: Option<EventHandler<CompositionEvent>>,
    oncompositionend: Option<EventHandler<CompositionEvent>>,
    oncopy: Option<EventHandler<ClipboardEvent>>,
    oncut: Option<EventHandler<ClipboardEvent>>,
    onpaste: Option<EventHandler<ClipboardEvent>>,
    #[props(default)] variant: TextareaVariant,
    #[props(default)] invalid: bool,
    #[props(extends = GlobalAttributes)]
    #[props(extends = textarea)]
    attributes: Vec<Attribute>,
    #[props(default = rsx! {})] children: Element,
) -> Element {
    let merged = Attributes::new()
        .class(variant.tw_classes())
        .attr("data-slot", "textarea")
        .attr("data-style", variant.class())
        .merge(attributes);
    rsx! {
        textarea {
            aria_invalid: invalid.then_some("true"),
            oninput: move |event| _ = oninput.map(|callback| callback(event)),
            onchange: move |event| _ = onchange.map(|callback| callback(event)),
            oninvalid: move |event| _ = oninvalid.map(|callback| callback(event)),
            onselect: move |event| _ = onselect.map(|callback| callback(event)),
            onselectionchange: move |event| _ = onselectionchange.map(|callback| callback(event)),
            onfocus: move |event| _ = onfocus.map(|callback| callback(event)),
            onblur: move |event| _ = onblur.map(|callback| callback(event)),
            onfocusin: move |event| _ = onfocusin.map(|callback| callback(event)),
            onfocusout: move |event| _ = onfocusout.map(|callback| callback(event)),
            onkeydown: move |event| _ = onkeydown.map(|callback| callback(event)),
            onkeypress: move |event| _ = onkeypress.map(|callback| callback(event)),
            onkeyup: move |event| _ = onkeyup.map(|callback| callback(event)),
            oncompositionstart: move |event| _ = oncompositionstart.map(|callback| callback(event)),
            oncompositionupdate: move |event| _ = oncompositionupdate.map(|callback| callback(event)),
            oncompositionend: move |event| _ = oncompositionend.map(|callback| callback(event)),
            oncopy: move |event| _ = oncopy.map(|callback| callback(event)),
            oncut: move |event| _ = oncut.map(|callback| callback(event)),
            onpaste: move |event| _ = onpaste.map(|callback| callback(event)),
            ..merged,
            {children}
        }
    }
}
