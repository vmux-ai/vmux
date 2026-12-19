use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::{LitStr, Visibility};

use super::{CommandEntry, IdentName};

pub(super) struct CommandsCodegen<'a> {
    commands: &'a [CommandEntry],
    vis: &'a Visibility,
}

impl<'a> CommandsCodegen<'a> {
    pub(super) fn new(commands: &'a [CommandEntry], vis: &'a Visibility) -> Self {
        Self { commands, vis }
    }

    pub(super) fn expand(&self) -> TokenStream {
        let mut structs = Vec::with_capacity(self.commands.len());
        let mut ids = Vec::with_capacity(self.commands.len());
        for command in self.commands {
            let ident = IdentName(&command.id).type_ident();
            let const_ident = IdentName(&command.id).const_ident();
            let id_lit = LitStr::new(&command.id, Span::call_site());
            ids.push(quote! { pub const #const_ident: &'static str = #id_lit; });
            structs.push(quote! {
                #[derive(::bevy_ecs::prelude::Component, Clone, Copy, Debug, PartialEq, Eq)]
                pub struct #ident;

                impl #ident {
                    pub const ID: &'static str = #id_lit;
                }
            });
        }
        let vis = self.vis;
        quote! {
            #[allow(dead_code)]
            #vis mod commands {
                pub mod ids {
                    #(#ids)*
                }

                #(#structs)*
            }
        }
    }
}
