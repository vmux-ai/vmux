use crate::case::to_snake_case;
use proc_macro2::TokenStream;
use syn::{Data, DeriveInput, Ident, Path};

use emit::expand_menu;
use parse::{Arguments, ParsedVariant};

mod emit;
mod parse;

pub(crate) struct Declaration {
    item: DeriveInput,
    crate_path: Path,
    standard_edit: Option<String>,
    submenus: Vec<SubmenuNode>,
    variants: Vec<VariantSpec>,
}

impl TryFrom<(TokenStream, DeriveInput, &str)> for Declaration {
    type Error = syn::Error;

    fn try_from(
        (args, mut item, default_crate): (TokenStream, DeriveInput, &str),
    ) -> syn::Result<Self> {
        let parsed_args = if args.is_empty() {
            Arguments::default()
        } else {
            syn::parse2::<Arguments>(args)?
        };
        let crate_path = match parsed_args.crate_path {
            Some(path) => path,
            None => syn::parse_str::<Path>(default_crate)?,
        };
        if !item.generics.params.is_empty() {
            return Err(syn::Error::new_spanned(
                &item.generics,
                "menu enum cannot have generic parameters",
            ));
        }
        let enum_prefix = to_snake_case(&item.ident.to_string());
        let Data::Enum(data) = &mut item.data else {
            return Err(syn::Error::new_spanned(
                &item,
                "menu attribute requires a unit-variant enum",
            ));
        };
        if data.variants.is_empty() {
            return Err(syn::Error::new_spanned(
                &item,
                "menu enum must declare at least one variant",
            ));
        }
        let mut submenus = Vec::new();
        let mut variants = Vec::new();
        let mut active_path: Option<Vec<String>> = None;
        for variant in &mut data.variants {
            let parsed = ParsedVariant::try_from((&mut *variant, enum_prefix.as_str()))?;
            for entry in parsed.submenus {
                match entry {
                    SubmenuAttr::StandardEdit(title) => {
                        submenus.push(SubmenuNode::StandardEdit(title));
                    }
                    SubmenuAttr::Path(path) => {
                        ensure_submenu_path(&mut submenus, &path);
                        active_path = Some(path);
                    }
                }
            }
            let Some(path) = active_path.as_ref() else {
                return Err(syn::Error::new_spanned(
                    &variant.ident,
                    "menu variant must follow a `#[submenu(\"...\")]` attribute",
                ));
            };
            let target = find_submenu_mut(&mut submenus, path)
                .ok_or_else(|| syn::Error::new_spanned(&variant.ident, "missing submenu path"))?;
            for node in parsed.leading {
                target.push(node);
            }
            target.push(MenuNode::Item(parsed.spec.clone()));
            variants.push(parsed.spec);
        }
        Ok(Self {
            item,
            crate_path,
            standard_edit: parsed_args.standard_edit,
            submenus,
            variants,
        })
    }
}

impl From<Declaration> for TokenStream {
    fn from(declaration: Declaration) -> Self {
        expand_menu(
            &declaration.item,
            &declaration.crate_path,
            declaration.standard_edit.as_deref(),
            &declaration.submenus,
            &declaration.variants,
        )
    }
}

fn ensure_submenu_path(roots: &mut Vec<SubmenuNode>, path: &[String]) {
    let Some((first, rest)) = path.split_first() else {
        return;
    };
    let index = roots
        .iter()
        .position(|node| matches!(node, SubmenuNode::Group { title, .. } if title == first));
    let index = match index {
        Some(existing) => existing,
        None => {
            roots.push(SubmenuNode::Group {
                title: first.clone(),
                children: Vec::new(),
            });
            roots.len() - 1
        }
    };
    if let SubmenuNode::Group { children, .. } = &mut roots[index] {
        ensure_nested_submenu(children, rest);
    }
}

fn ensure_nested_submenu(children: &mut Vec<MenuNode>, path: &[String]) {
    let Some((first, rest)) = path.split_first() else {
        return;
    };
    let index = children.iter().position(|node| {
        matches!(
            node,
            MenuNode::Submenu(SubmenuNode::Group { title, .. }) if title == first
        )
    });
    let index = match index {
        Some(existing) => existing,
        None => {
            children.push(MenuNode::Submenu(SubmenuNode::Group {
                title: first.clone(),
                children: Vec::new(),
            }));
            children.len() - 1
        }
    };
    if let MenuNode::Submenu(SubmenuNode::Group { children, .. }) = &mut children[index] {
        ensure_nested_submenu(children, rest);
    }
}

fn find_submenu_mut<'a>(
    roots: &'a mut [SubmenuNode],
    path: &[String],
) -> Option<&'a mut Vec<MenuNode>> {
    let (first, rest) = path.split_first()?;
    let root = roots
        .iter_mut()
        .find(|node| matches!(node, SubmenuNode::Group { title, .. } if title == first))?;
    let SubmenuNode::Group { children, .. } = root else {
        return None;
    };
    find_nested_mut(children, rest)
}

fn find_nested_mut<'a>(
    children: &'a mut Vec<MenuNode>,
    path: &[String],
) -> Option<&'a mut Vec<MenuNode>> {
    let Some((first, rest)) = path.split_first() else {
        return Some(children);
    };
    let child = children.iter_mut().find(|node| {
        matches!(
            node,
            MenuNode::Submenu(SubmenuNode::Group { title, .. }) if title == first
        )
    })?;
    let MenuNode::Submenu(SubmenuNode::Group { children, .. }) = child else {
        return None;
    };
    find_nested_mut(children, rest)
}

enum SubmenuNode {
    StandardEdit(String),
    Group {
        title: String,
        children: Vec<MenuNode>,
    },
}

enum MenuNode {
    Submenu(SubmenuNode),
    Separator,
    Predefined(&'static str),
    Item(VariantSpec),
}

enum SubmenuAttr {
    Path(Vec<String>),
    StandardEdit(String),
}

#[derive(Clone)]
struct VariantSpec {
    ident: Ident,
    id: String,
    label: String,
    enabled: bool,
    accelerator: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;
    use syn::parse_quote;

    #[test]
    fn menu_macro_expands_submenus_items_separators_predefined_and_standard_edit() {
        let item: DeriveInput = parse_quote! {
            #[derive(Clone, Copy, Debug, PartialEq, Eq)]
            enum StudioMenu {
                #[submenu("Studio")]
                #[predefined(about)]
                #[separator]
                #[item("Quit Studio", id = "studio_quit", accelerator = "super+q")]
                Quit,
                #[submenu("File > Recent")]
                #[item("Open...", accelerator = "super+o", enabled = false)]
                Open,
            }
        };
        let declaration =
            Declaration::try_from((quote!(standard_edit = "Edit"), item, "::vmux_window::menu"))
                .unwrap();
        let output = TokenStream::from(declaration).to_string();
        assert!(
            output.contains("impl :: core :: convert :: From < StudioMenu > for & 'static str")
        );
        assert!(
            output
                .contains("pub const PLUGIN : :: vmux_window :: menu :: MenuActionPlugin < Self >")
        );
        assert!(output.contains("StudioMenu :: Quit => \"studio_quit\""));
        assert!(output.contains("StudioMenu :: Open => \"studio_menu_open\""));
        assert!(output.contains("Predefined :: About"));
        assert!(output.contains("Separator"));
        assert!(output.contains("Submenu :: from (\"Edit\")"));
        assert!(output.contains("Predefined :: Undo"));
        assert!(output.contains(
            "accelerator : :: core :: option :: Option :: Some (:: std :: string :: String :: from (\"super+o\"))"
        ));
    }

    #[test]
    fn menu_macro_rejects_variant_without_submenu_and_non_unit_variants() {
        let missing_submenu: DeriveInput = parse_quote! {
            enum BadMenu {
                Open,
            }
        };
        assert!(Declaration::try_from((quote!(), missing_submenu, "::vmux_window::menu")).is_err());

        let tuple_variant: DeriveInput = parse_quote! {
            enum BadMenu {
                #[submenu("File")]
                Open(String),
            }
        };
        assert!(Declaration::try_from((quote!(), tuple_variant, "::vmux_window::menu")).is_err());
    }
}
