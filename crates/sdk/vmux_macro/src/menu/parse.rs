use crate::case::{to_snake_case, to_title_case};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Attribute, Fields, Ident, LitBool, LitStr, Path, Token, Variant};

use super::{MenuNode, SubmenuAttr, VariantSpec};

#[derive(Default)]
pub(super) struct Arguments {
    pub(super) crate_path: Option<Path>,
    pub(super) standard_edit: Option<String>,
}

impl Parse for Arguments {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut parsed = Self::default();
        while !input.is_empty() {
            if input.peek(Token![crate]) {
                input.parse::<Token![crate]>()?;
                input.parse::<Token![=]>()?;
                parsed.crate_path = Some(input.parse()?);
            } else {
                let key: Ident = input.parse()?;
                if key == "standard_edit" {
                    if input.peek(Token![=]) {
                        input.parse::<Token![=]>()?;
                        let title: LitStr = input.parse()?;
                        parsed.standard_edit = Some(title.value());
                    } else {
                        parsed.standard_edit = Some("Edit".to_string());
                    }
                } else {
                    return Err(syn::Error::new_spanned(
                        key,
                        "expected `crate = ...` or `standard_edit`",
                    ));
                }
            }
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(parsed)
    }
}

pub(super) struct ParsedVariant {
    pub(super) submenus: Vec<SubmenuAttr>,
    pub(super) leading: Vec<MenuNode>,
    pub(super) spec: VariantSpec,
}

impl TryFrom<(&mut Variant, &str)> for ParsedVariant {
    type Error = syn::Error;

    fn try_from((variant, enum_prefix): (&mut Variant, &str)) -> syn::Result<Self> {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new_spanned(
                &variant.fields,
                "menu variants must be unit variants",
            ));
        }
        let mut submenus = Vec::new();
        let mut leading = Vec::new();
        let mut item_options: Option<ItemOptions> = None;
        let mut kept = Vec::with_capacity(variant.attrs.len());
        for attr in variant.attrs.drain(..) {
            if attr.path().is_ident("submenu") {
                submenus.push(parse_submenu_attr(&attr)?);
            } else if attr.path().is_ident("separator") {
                if !matches!(attr.meta, syn::Meta::Path(_)) {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "`#[separator]` takes no arguments",
                    ));
                }
                leading.push(MenuNode::Separator);
            } else if attr.path().is_ident("predefined") {
                leading.push(MenuNode::Predefined(parse_predefined_attr(&attr)?));
            } else if attr.path().is_ident("item") {
                item_options = Some(attr.parse_args::<ItemOptions>()?);
            } else {
                kept.push(attr);
            }
        }
        variant.attrs = kept;
        let ident = variant.ident.clone();
        let ident_name = ident.to_string();
        let default_label = to_title_case(&ident_name);
        let default_id = format!("{enum_prefix}_{}", to_snake_case(&ident_name));
        let options = item_options.unwrap_or_default();
        Ok(Self {
            submenus,
            leading,
            spec: VariantSpec {
                ident,
                id: options.id.unwrap_or(default_id),
                label: options.label.unwrap_or(default_label),
                enabled: options.enabled.unwrap_or(true),
                accelerator: options.accelerator,
            },
        })
    }
}

fn parse_submenu_attr(attr: &Attribute) -> syn::Result<SubmenuAttr> {
    attr.parse_args_with(|input: ParseStream| {
        let title: LitStr = input.parse()?;
        if input.is_empty() {
            let segments = title
                .value()
                .split(" > ")
                .map(str::trim)
                .filter(|segment| !segment.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>();
            if segments.is_empty() {
                return Err(syn::Error::new_spanned(
                    title,
                    "submenu title cannot be empty",
                ));
            }
            return Ok(SubmenuAttr::Path(segments));
        }
        input.parse::<Token![,]>()?;
        let key: Ident = input.parse()?;
        if key != "standard" {
            return Err(syn::Error::new_spanned(key, "expected `standard = edit`"));
        }
        input.parse::<Token![=]>()?;
        let preset: Ident = input.parse()?;
        if preset != "edit" {
            return Err(syn::Error::new_spanned(preset, "expected `edit`"));
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
        if !input.is_empty() {
            return Err(input.error("unexpected trailing tokens"));
        }
        Ok(SubmenuAttr::StandardEdit(title.value()))
    })
}

fn parse_predefined_attr(attr: &Attribute) -> syn::Result<&'static str> {
    let ident: Ident = attr.parse_args()?;
    match ident.to_string().as_str() {
        "about" => Ok("About"),
        "undo" => Ok("Undo"),
        "redo" => Ok("Redo"),
        "cut" => Ok("Cut"),
        "copy" => Ok("Copy"),
        "paste" => Ok("Paste"),
        "select_all" => Ok("SelectAll"),
        "minimize" => Ok("Minimize"),
        "maximize" => Ok("Maximize"),
        "fullscreen" => Ok("Fullscreen"),
        "hide" => Ok("Hide"),
        "hide_others" => Ok("HideOthers"),
        "show_all" => Ok("ShowAll"),
        "close_window" => Ok("CloseWindow"),
        "quit" => Ok("Quit"),
        "services" => Ok("Services"),
        "bring_all_to_front" => Ok("BringAllToFront"),
        _ => Err(syn::Error::new_spanned(
            ident,
            "unknown predefined menu item",
        )),
    }
}

#[derive(Default)]
struct ItemOptions {
    label: Option<String>,
    id: Option<String>,
    accelerator: Option<String>,
    enabled: Option<bool>,
}

impl Parse for ItemOptions {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut options = Self::default();
        if input.peek(LitStr) {
            let label: LitStr = input.parse()?;
            options.label = Some(label.value());
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }
        let entries = Punctuated::<ItemOption, Token![,]>::parse_terminated(input)?;
        for entry in entries {
            match entry {
                ItemOption::Id(value) => options.id = Some(value),
                ItemOption::Accelerator(value) => options.accelerator = Some(value),
                ItemOption::Enabled(value) => options.enabled = Some(value),
            }
        }
        Ok(options)
    }
}

enum ItemOption {
    Id(String),
    Accelerator(String),
    Enabled(bool),
}

impl Parse for ItemOption {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let key: Ident = input.parse()?;
        input.parse::<Token![=]>()?;
        if key == "id" {
            Ok(Self::Id(input.parse::<LitStr>()?.value()))
        } else if key == "accelerator" {
            Ok(Self::Accelerator(input.parse::<LitStr>()?.value()))
        } else if key == "enabled" {
            Ok(Self::Enabled(input.parse::<LitBool>()?.value()))
        } else {
            Err(syn::Error::new_spanned(
                key,
                "expected `id`, `accelerator`, or `enabled`",
            ))
        }
    }
}
