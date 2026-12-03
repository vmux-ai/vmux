use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Ident, Path};

use super::{MenuNode, SubmenuNode};

pub(super) fn emit_submenu(
    node: &SubmenuNode,
    parent: &Ident,
    crate_path: &Path,
    enum_name: &Ident,
    counter: &mut usize,
    stmts: &mut Vec<TokenStream>,
) {
    match node {
        SubmenuNode::StandardEdit(title) => {
            stmts.push(quote! {
                commands.spawn((
                    #crate_path::Submenu::standard_edit(#title),
                    #crate_path::macro_support::ChildOf(#parent),
                ));
            });
        }
        SubmenuNode::Group { title, children } => {
            let ident = format_ident!("submenu_{}", *counter);
            *counter += 1;
            stmts.push(quote! {
                let #ident = commands
                    .spawn((
                        #crate_path::Submenu::new(#title),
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
                            Some(value) => quote!(.with_accelerator(#value)),
                            None => quote!(),
                        };
                        stmts.push(quote! {
                            commands.spawn((
                                #crate_path::Entry::new(#label, #enabled)
                                    .with_id(#id)
                                    #accel,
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
