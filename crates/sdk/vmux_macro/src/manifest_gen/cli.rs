use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::{LitStr, Path as SynPath, Visibility};

use super::{CliArgKind, CliArgumentEntry, CliCommandEntry, CliSection, IdentName};

pub(super) struct CliCodegen<'a> {
    cli: &'a CliSection,
    vis: &'a Visibility,
    crate_path: &'a SynPath,
}

impl<'a> CliCodegen<'a> {
    pub(super) fn new(cli: &'a CliSection, vis: &'a Visibility, crate_path: &'a SynPath) -> Self {
        Self {
            cli,
            vis,
            crate_path,
        }
    }

    pub(super) fn expand(&self) -> TokenStream {
        let mut items = Vec::new();
        self.collect(&self.cli.commands, &mut items);
        if items.is_empty() {
            return TokenStream::new();
        }
        let vis = self.vis;
        quote! {
            #[allow(dead_code)]
            #vis mod cli_commands {
                #(#items)*
            }
        }
    }

    fn collect(&self, commands: &[CliCommandEntry], out: &mut Vec<TokenStream>) {
        for command in commands {
            if !command.subcommand_required && command.tool.is_none() {
                out.push(self.expand_command(command));
            }
            self.collect(&command.commands, out);
        }
    }

    fn expand_command(&self, command: &CliCommandEntry) -> TokenStream {
        let ident = IdentName(&command.id).type_ident();
        let command_lit = LitStr::new(&command.id, Span::call_site());
        let crate_path = self.crate_path;
        let private = quote!(#crate_path::__private);
        let args: Vec<&CliArgumentEntry> = command
            .arguments
            .iter()
            .filter(|arg| {
                arg.tool_arg.is_some() || !matches!(arg.id.as_str(), "json" | "anchor" | "profile")
            })
            .collect();
        let (definition, parse_body) = if args.is_empty() {
            (
                quote! {
                    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
                    pub struct #ident;
                },
                quote! {
                    let _ = invocation;
                    ::core::result::Result::Ok(Self)
                },
            )
        } else {
            let mut fields = Vec::with_capacity(args.len());
            let mut inits = Vec::with_capacity(args.len());
            for arg in args {
                let (field_ident, _) = IdentName(&arg.id).field_ident();
                let (field_ty, parse_expr) = CliArgMapper(arg).map();
                fields.push(quote! { pub #field_ident: #field_ty });
                inits.push(quote! { #field_ident: #parse_expr });
            }
            (
                quote! {
                    #[derive(Clone, Debug, PartialEq, Eq)]
                    pub struct #ident { #(#fields,)* }
                },
                quote! {
                    let ops = #private::CliInvocationOps(invocation);
                    ::core::result::Result::Ok(Self { #(#inits,)* })
                },
            )
        };
        quote! {
            #definition
            impl #private::Component for #ident {
                const STORAGE_TYPE: #private::StorageType = #private::StorageType::Table;
                type Mutability = #private::Mutable;
            }
            impl ::core::convert::TryFrom<&#private::CliInvocation> for #ident {
                type Error = ::std::string::String;
                fn try_from(invocation: &#private::CliInvocation) -> ::core::result::Result<Self, Self::Error> {
                    #parse_body
                }
            }
            impl #crate_path::cli::CliCommandInput for #ident {
                const COMMAND: &'static str = #command_lit;
                fn parse_invocation(invocation: &#private::CliInvocation) -> ::core::result::Result<Self, ::std::string::String> {
                    <Self as ::core::convert::TryFrom<&#private::CliInvocation>>::try_from(invocation)
                }
            }
            #private::inventory::submit! {
                #crate_path::cli::CliCommandRegistration {
                    command: #command_lit,
                    insert: <#ident as #crate_path::cli::CliCommandInput>::insert_parsed,
                }
            }
        }
    }
}

struct CliArgMapper<'a>(&'a CliArgumentEntry);

impl CliArgMapper<'_> {
    fn map(&self) -> (TokenStream, TokenStream) {
        let arg = self.0;
        let id = LitStr::new(&arg.id, Span::call_site());
        if arg.flag || arg.arg_type == CliArgKind::Flag {
            return (quote! { bool }, quote! { ops.flag(#id) });
        }
        let scalar = self.scalar_type();
        if arg.multiple {
            let expr = if arg.arg_type == CliArgKind::String {
                quote! {
                    ops.values(#id)
                        .into_iter()
                        .map(::std::string::ToString::to_string)
                        .collect::<::std::vec::Vec<_>>()
                }
            } else {
                quote! {
                    ops.values(#id)
                        .into_iter()
                        .map(|raw| {
                            raw.parse::<#scalar>()
                                .map_err(|_| ::std::format!("invalid {} value: {raw}", #id))
                        })
                        .collect::<::core::result::Result<::std::vec::Vec<_>, _>>()?
                }
            };
            return (quote! { ::std::vec::Vec<#scalar> }, expr);
        }
        if arg.required {
            let expr = if arg.arg_type == CliArgKind::String {
                quote! {
                    ops.value(#id)
                        .map(::std::string::ToString::to_string)
                        .ok_or_else(|| ::std::format!("missing required argument: {}", #id))?
                }
            } else {
                quote! {
                    {
                        let raw = ops
                            .value(#id)
                            .ok_or_else(|| ::std::format!("missing required argument: {}", #id))?;
                        raw.parse::<#scalar>()
                            .map_err(|_| ::std::format!("invalid {} value: {raw}", #id))?
                    }
                }
            };
            return (scalar, expr);
        }
        let expr = if arg.arg_type == CliArgKind::String {
            quote! {
                ops.value(#id).map(::std::string::ToString::to_string)
            }
        } else {
            quote! {
                match ops.value(#id) {
                    ::core::option::Option::Some(raw) => ::core::option::Option::Some(
                        raw.parse::<#scalar>()
                            .map_err(|_| ::std::format!("invalid {} value: {raw}", #id))?,
                    ),
                    ::core::option::Option::None => ::core::option::Option::None,
                }
            }
        };
        (quote! { ::core::option::Option<#scalar> }, expr)
    }

    fn scalar_type(&self) -> TokenStream {
        match self.0.arg_type {
            CliArgKind::String => quote! { ::std::string::String },
            CliArgKind::Int => quote! { i64 },
            CliArgKind::Uint => quote! { u64 },
            CliArgKind::Bool | CliArgKind::Flag => quote! { bool },
        }
    }
}
