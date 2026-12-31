use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{DeriveInput, Ident, Path};

use super::{MenuNode, SubmenuNode, VariantSpec};

pub(super) fn expand_menu(
    item: &DeriveInput,
    crate_path: &Path,
    standard_edit: Option<&str>,
    submenus: &[SubmenuNode],
    variants: &[VariantSpec],
) -> TokenStream {
    let name = &item.ident;
    let id_arms = variants.iter().map(|spec| {
        let ident = &spec.ident;
        let id = &spec.id;
        quote!(#name::#ident => #id)
    });

    let mut stmts = Vec::new();
    let mut counter = 0usize;
    for submenu in submenus {
        emit_submenu(
            submenu,
            &format_ident!("bar"),
            crate_path,
            name,
            &mut counter,
            &mut stmts,
        );
    }
    if let Some(title) = standard_edit {
        stmts.push(quote! {
            let standard_edit = commands
                .spawn((
                    #crate_path::Submenu::from(#title),
                    #crate_path::macro_support::ChildOf(bar),
                ))
                .id();
            commands.spawn((#crate_path::Predefined::Undo, #crate_path::macro_support::ChildOf(standard_edit)));
            commands.spawn((#crate_path::Predefined::Redo, #crate_path::macro_support::ChildOf(standard_edit)));
            commands.spawn((#crate_path::Separator, #crate_path::macro_support::ChildOf(standard_edit)));
            commands.spawn((#crate_path::Predefined::Cut, #crate_path::macro_support::ChildOf(standard_edit)));
            commands.spawn((#crate_path::Predefined::Copy, #crate_path::macro_support::ChildOf(standard_edit)));
            commands.spawn((#crate_path::Predefined::Paste, #crate_path::macro_support::ChildOf(standard_edit)));
            commands.spawn((#crate_path::Predefined::SelectAll, #crate_path::macro_support::ChildOf(standard_edit)));
        });
    }

    quote! {
        #[derive(#crate_path::macro_support::Component)]
        #item

        impl ::core::convert::From<#name> for &'static str {
            fn from(action: #name) -> Self {
                match action {
                    #(#id_arms,)*
                }
            }
        }

        impl ::core::convert::From<#name> for ::std::string::String {
            fn from(action: #name) -> Self {
                ::std::string::String::from(<&'static str>::from(action))
            }
        }

        impl #name {
            pub const PLUGIN: #crate_path::MenuActionPlugin<Self> =
                #crate_path::MenuActionPlugin::new(|commands, mut about| {
                    let bar = commands.spawn(#crate_path::MenuBar).id();
                    #(#stmts)*
                    let _ = &mut about;
                    bar
                });
        }
    }
}

fn emit_submenu(
    node: &SubmenuNode,
    parent: &Ident,
    crate_path: &Path,
    enum_name: &Ident,
    counter: &mut usize,
    stmts: &mut Vec<TokenStream>,
) {
    match node {
        SubmenuNode::StandardEdit(title) => {
            let ident = format_ident!("standard_edit_{}", *counter);
            *counter += 1;
            stmts.push(quote! {
                let #ident = commands
                    .spawn((
                        #crate_path::Submenu::from(#title),
                        #crate_path::macro_support::ChildOf(#parent),
                    ))
                    .id();
                commands.spawn((#crate_path::Predefined::Undo, #crate_path::macro_support::ChildOf(#ident)));
                commands.spawn((#crate_path::Predefined::Redo, #crate_path::macro_support::ChildOf(#ident)));
                commands.spawn((#crate_path::Separator, #crate_path::macro_support::ChildOf(#ident)));
                commands.spawn((#crate_path::Predefined::Cut, #crate_path::macro_support::ChildOf(#ident)));
                commands.spawn((#crate_path::Predefined::Copy, #crate_path::macro_support::ChildOf(#ident)));
                commands.spawn((#crate_path::Predefined::Paste, #crate_path::macro_support::ChildOf(#ident)));
                commands.spawn((#crate_path::Predefined::SelectAll, #crate_path::macro_support::ChildOf(#ident)));
            });
        }
        SubmenuNode::Group { title, children } => {
            let ident = format_ident!("submenu_{}", *counter);
            *counter += 1;
            stmts.push(quote! {
                let #ident = commands
                    .spawn((
                        #crate_path::Submenu::from(#title),
                        #crate_path::macro_support::ChildOf(#parent),
                    ))
                    .id();
            });
            for child in children {
                match child {
                    MenuNode::Submenu(nested) => {
                        emit_submenu(nested, &ident, crate_path, enum_name, counter, stmts);
                    }
                    MenuNode::Separator => {
                        stmts.push(quote! {
                            commands.spawn((
                                #crate_path::Separator,
                                #crate_path::macro_support::ChildOf(#ident),
                            ));
                        });
                    }
                    MenuNode::Predefined(kind) => {
                        let variant = format_ident!("{kind}");
                        if *kind == "About" {
                            stmts.push(quote! {
                                let about_entity = commands
                                    .spawn((
                                        #crate_path::Predefined::About,
                                        #crate_path::macro_support::ChildOf(#ident),
                                    ))
                                    .id();
                                if let ::core::option::Option::Some(metadata) = about.take() {
                                    commands.entity(about_entity).insert(metadata);
                                }
                            });
                        } else {
                            stmts.push(quote! {
                                commands.spawn((
                                    #crate_path::Predefined::#variant,
                                    #crate_path::macro_support::ChildOf(#ident),
                                ));
                            });
                        }
                    }
                    MenuNode::Item(spec) => {
                        let variant = &spec.ident;
                        let label = &spec.label;
                        let enabled = spec.enabled;
                        let id = &spec.id;
                        let accel = match &spec.accelerator {
                            Some(value) => {
                                quote!(::core::option::Option::Some(::std::string::String::from(#value)))
                            }
                            None => quote!(::core::option::Option::None),
                        };
                        stmts.push(quote! {
                            commands.spawn((
                                #crate_path::Entry {
                                    id: ::core::option::Option::Some(::std::string::String::from(#id)),
                                    label: ::std::string::String::from(#label),
                                    enabled: #enabled,
                                    accelerator: #accel,
                                },
                                #enum_name::#variant,
                                #crate_path::macro_support::ChildOf(#ident),
                            ));
                        });
                    }
                }
            }
        }
    }
}
