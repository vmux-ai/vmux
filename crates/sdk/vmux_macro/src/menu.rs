use heck::ToSnakeCase;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Ident, Path};

use emit::emit_submenu;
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

impl Declaration {
    pub(crate) fn parse(
        args: TokenStream,
        mut item: DeriveInput,
        default_crate: &str,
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
        let enum_prefix = item.ident.to_string().to_snake_case();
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
            let parsed = ParsedVariant::parse(variant, &enum_prefix)?;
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

    pub(crate) fn expand(&self) -> TokenStream {
        let item = &self.item;
        let name = &item.ident;
        let crate_path = &self.crate_path;

        let id_arms = self.variants.iter().map(|spec| {
            let ident = &spec.ident;
            let id = &spec.id;
            quote!(Self::#ident => #id)
        });

        let mut stmts = Vec::new();
        let mut counter = 0usize;
        for submenu in &self.submenus {
            emit_submenu(
                submenu,
                &format_ident!("bar"),
                crate_path,
                name,
                &mut counter,
                &mut stmts,
            );
        }
        if let Some(title) = &self.standard_edit {
            stmts.push(quote! {
                commands.spawn((
                    #crate_path::Submenu::standard_edit(#title),
                    #crate_path::macro_support::ChildOf(bar),
                ));
            });
        }

        quote! {
            #[derive(#crate_path::macro_support::Component)]
            #item

            impl #crate_path::MenuAction for #name {
                fn id(self) -> &'static str {
                    match self {
                        #(#id_arms,)*
                    }
                }

                fn spawn(
                    commands: &mut #crate_path::macro_support::Commands,
                    mut about: ::core::option::Option<#crate_path::About>,
                ) -> #crate_path::macro_support::Entity {
                    let bar = commands.spawn(#crate_path::MenuBar).id();
                    #(#stmts)*
                    let _ = &mut about;
                    bar
                }
            }
        }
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
            Declaration::parse(quote!(standard_edit = "Edit"), item, "::vmux_menu").unwrap();
        let output = declaration.expand().to_string();
        assert!(output.contains("impl :: vmux_menu :: MenuAction for StudioMenu"));
        assert!(output.contains("Self :: Quit => \"studio_quit\""));
        assert!(output.contains("Self :: Open => \"studio_menu_open\""));
        assert!(output.contains("Predefined :: About"));
        assert!(output.contains("Separator"));
        assert!(output.contains("Submenu :: standard_edit (\"Edit\")"));
        assert!(output.contains("with_accelerator (\"super+o\")"));
    }

    #[test]
    fn menu_macro_rejects_variant_without_submenu_and_non_unit_variants() {
        let missing_submenu: DeriveInput = parse_quote! {
            enum BadMenu {
                Open,
            }
        };
        assert!(Declaration::parse(quote!(), missing_submenu, "::vmux_menu").is_err());

        let tuple_variant: DeriveInput = parse_quote! {
            enum BadMenu {
                #[submenu("File")]
                Open(String),
            }
        };
        assert!(Declaration::parse(quote!(), tuple_variant, "::vmux_menu").is_err());
    }
}
