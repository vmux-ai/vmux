use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::parse::{Parse, ParseStream};
use syn::{
    Data, DeriveInput, Fields, GenericArgument, Ident, LitStr, Path, PathArguments, Token, Type,
};

pub(crate) struct Declaration {
    item: DeriveInput,
    command: LitStr,
    crate_path: Path,
    fields: Option<Vec<(Ident, Type, LitStr)>>,
}

impl TryFrom<(TokenStream, DeriveInput, &str)> for Declaration {
    type Error = syn::Error;

    fn try_from(
        (args, mut item, default_crate): (TokenStream, DeriveInput, &str),
    ) -> syn::Result<Self> {
        if !item.generics.params.is_empty() || item.generics.where_clause.is_some() {
            return Err(syn::Error::new_spanned(
                &item.generics,
                "#[cli_command] cannot be used on a generic struct",
            ));
        }
        let parsed = syn::parse2::<Arguments>(args)?;
        let Some(command) = parsed.command else {
            return Err(syn::Error::new_spanned(
                &item.ident,
                "#[cli_command] requires a command ID string literal",
            ));
        };
        let crate_path = match parsed.crate_path {
            Some(path) => path,
            None => syn::parse_str::<Path>(default_crate)?,
        };
        let fields = match &mut item.data {
            Data::Struct(data) => match &mut data.fields {
                Fields::Unit => None,
                Fields::Named(named) => {
                    let mut parsed_fields = Vec::with_capacity(named.named.len());
                    for field in &mut named.named {
                        let ident = field.ident.clone().ok_or_else(|| {
                            syn::Error::new_spanned(&*field, "named field has ident")
                        })?;
                        let mut override_name = None;
                        for attr in &field.attrs {
                            if !attr.path().is_ident("cli") {
                                continue;
                            }
                            let arg: FieldArg = attr.parse_args()?;
                            if override_name.is_some() {
                                return Err(syn::Error::new_spanned(
                                    attr,
                                    "duplicate #[cli(...)] attribute",
                                ));
                            }
                            override_name = Some(arg.arg);
                        }
                        field.attrs.retain(|attr| !attr.path().is_ident("cli"));
                        let arg_name = override_name
                            .unwrap_or_else(|| LitStr::new(&ident.to_string(), ident.span()));
                        parsed_fields.push((ident, field.ty.clone(), arg_name));
                    }
                    Some(parsed_fields)
                }
                Fields::Unnamed(_) => {
                    return Err(syn::Error::new_spanned(
                        &item,
                        "#[cli_command] applies to a unit or named-field struct",
                    ));
                }
            },
            _ => {
                return Err(syn::Error::new_spanned(
                    &item,
                    "#[cli_command] applies to a unit or named-field struct",
                ));
            }
        };
        Ok(Self {
            item,
            command,
            crate_path,
            fields,
        })
    }
}

impl From<Declaration> for TokenStream {
    fn from(declaration: Declaration) -> Self {
        let emitted = &declaration.item;
        let ident = &emitted.ident;
        let command = &declaration.command;
        let crate_path = &declaration.crate_path;
        let body = match &declaration.fields {
            None => quote! {
                let _ = invocation;
                ::core::result::Result::Ok(Self)
            },
            Some(fields) => {
                let inits = fields.iter().map(|(field_ident, ty, arg_name)| {
                    let expr = CommandFields(ty, arg_name, crate_path);
                    quote! { #field_ident: #expr }
                });
                quote! {
                    ::core::result::Result::Ok(Self {
                        #(#inits,)*
                    })
                }
            }
        };

        quote! {
            #emitted

            impl ::core::convert::TryFrom<&::vmux_ecs::cli::CliInvocation> for #ident {
                type Error = #crate_path::cli::CliCommandParseError;

                fn try_from(
                    invocation: &::vmux_ecs::cli::CliInvocation,
                ) -> ::core::result::Result<Self, Self::Error> {
                    #body
                }
            }

            impl #ident {
                pub const COMMAND: &'static str = #command;
                pub const REGISTRATION: #crate_path::cli::CliCommandRegistration =
                    #crate_path::cli::CliCommandRegistration {
                        command: #command,
                        insert: |entity, invocation, commands| {
                            let parsed = <Self as ::core::convert::TryFrom<
                                &::vmux_ecs::cli::CliInvocation,
                            >>::try_from(invocation)?;
                            commands.entity(entity).insert(parsed);
                            ::core::result::Result::Ok(())
                        },
                    };
            }
        }
    }
}

struct CommandFields<'a>(&'a Type, &'a LitStr, &'a Path);

impl ToTokens for CommandFields<'_> {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let (ty, arg_name, crate_path) = (self.0, self.1, self.2);
        let segment = match ty {
            Type::Path(path) if path.qself.is_none() => path.path.segments.last(),
            _ => None,
        };
        if segment.is_some_and(|seg| seg.ident == "bool" && seg.arguments.is_empty()) {
            quote! { ::vmux_ecs::cli::CliFlag::from((invocation, #arg_name)).0 }.to_tokens(tokens);
            return;
        }
        let arg = quote! { ::vmux_ecs::cli::CliArgValue::from((invocation, #arg_name)).0 };
        let err = quote! { #crate_path::cli::CliCommandParseError };
        if segment.is_some_and(|seg| seg.ident == "String" && seg.arguments.is_empty()) {
            quote! { #arg.map(::std::string::ToString::to_string).ok_or(#err::MissingArgument(#arg_name))? }
                .to_tokens(tokens);
            return;
        }
        let inner = segment.and_then(|seg| {
            let PathArguments::AngleBracketed(args) = &seg.arguments else {
                return None;
            };
            if args.args.len() != 1 {
                return None;
            }
            match args.args.first()? {
                GenericArgument::Type(inner) => Some((&seg.ident, inner)),
                _ => None,
            }
        });
        if let Some((wrapper, inner)) = inner {
            let inner_is_string = matches!(
                inner,
                Type::Path(path)
                    if path.qself.is_none()
                        && path
                            .path
                            .segments
                            .last()
                            .is_some_and(|seg| seg.ident == "String" && seg.arguments.is_empty())
            );
            if wrapper == "Option" {
                let expr = if inner_is_string {
                    quote! { #arg.map(::std::string::ToString::to_string) }
                } else {
                    quote! {
                        match #arg {
                            ::core::option::Option::Some(raw) => ::core::option::Option::Some(
                                raw.parse::<#inner>().map_err(|_| #err::InvalidValue { argument: #arg_name, value: raw.to_string() })?,
                            ),
                            ::core::option::Option::None => ::core::option::Option::None,
                        }
                    }
                };
                expr.to_tokens(tokens);
                return;
            }
            if wrapper == "Vec" && inner_is_string {
                quote! {
                    ::vmux_ecs::cli::CliArgValues::from((invocation, #arg_name))
                        .0.into_iter().map(::std::string::ToString::to_string).collect()
                }
                .to_tokens(tokens);
                return;
            }
        }
        quote! {{
            let raw = #arg.ok_or(#err::MissingArgument(#arg_name))?;
            raw.parse::<#ty>().map_err(|_| #err::InvalidValue { argument: #arg_name, value: raw.to_string() })?
        }}
        .to_tokens(tokens);
    }
}

#[derive(Default)]
struct Arguments {
    command: Option<LitStr>,
    crate_path: Option<Path>,
}

impl Parse for Arguments {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            if input.peek(LitStr) {
                let command: LitStr = input.parse()?;
                if command.value().trim().is_empty() {
                    return Err(syn::Error::new_spanned(
                        command,
                        "command ID cannot be empty",
                    ));
                }
                if args.command.is_some() {
                    return Err(syn::Error::new_spanned(command, "duplicate command ID"));
                }
                args.command = Some(command);
            } else if input.peek(Token![crate]) {
                let key = input.parse::<Token![crate]>()?;
                if args.crate_path.is_some() {
                    return Err(syn::Error::new_spanned(key, "duplicate `crate`"));
                }
                input.parse::<Token![=]>()?;
                args.crate_path = Some(input.parse()?);
            } else {
                let key: Ident = input.parse()?;
                return Err(syn::Error::new_spanned(
                    key,
                    "expected a command ID string literal or `crate = path`",
                ));
            }
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            } else if !input.is_empty() {
                return Err(input.error("expected `,`"));
            }
        }
        Ok(args)
    }
}

struct FieldArg {
    arg: LitStr,
}

impl Parse for FieldArg {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let key: Ident = input.parse()?;
        if key != "arg" {
            return Err(syn::Error::new_spanned(key, "expected `arg = \"...\"`"));
        }
        input.parse::<Token![=]>()?;
        let arg: LitStr = input.parse()?;
        if arg.value().trim().is_empty() {
            return Err(syn::Error::new_spanned(
                arg,
                "CLI argument name cannot be empty",
            ));
        }
        if !input.is_empty() {
            return Err(input.error("unexpected token in #[cli(...)]"));
        }
        Ok(Self { arg })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn expands_named_and_unit_cli_command_structs() {
        let unit: DeriveInput = parse_quote! {
            #[derive(Component)]
            struct BookmarkListCommand;
        };
        let unit_decl =
            Declaration::try_from((quote!("agent.bookmark.list"), unit, "::vmux_feature")).unwrap();
        let unit_out = TokenStream::from(unit_decl).to_string();
        assert!(unit_out.contains("pub const COMMAND : & 'static str = \"agent.bookmark.list\""));
        assert!(unit_out.contains("TryFrom < & :: vmux_ecs :: cli :: CliInvocation >"));
        assert!(
            unit_out.contains(
                "pub const REGISTRATION : :: vmux_feature :: cli :: CliCommandRegistration"
            )
        );
        assert!(!unit_out.contains("CliCommandInput"));
        assert!(!unit_out.contains("inventory"));

        let named: DeriveInput = parse_quote! {
            #[derive(Component)]
            struct SampleCommand {
                question: String,
                options: Vec<String>,
                limit: Option<u64>,
                submit: bool,
                #[cli(arg = "ref")]
                reference: Option<u32>,
            }
        };
        let named_decl =
            Declaration::try_from((quote!("agent.sample"), named, "::vmux_feature")).unwrap();
        let named_out = TokenStream::from(named_decl).to_string();
        assert!(!named_out.contains("# [cli (arg = \"ref\")]"));
        assert!(named_out.contains("CliFlag :: from ((invocation , \"submit\")) . 0"));
        assert!(named_out.contains("CliArgValues :: from ((invocation , \"options\")) . 0"));
        assert!(named_out.contains("CliArgValue :: from ((invocation , \"ref\")) . 0"));
        assert!(named_out.contains("raw . parse :: < u64 >"));
    }

    #[test]
    fn rejects_invalid_cli_command_declarations() {
        let cases: Vec<(TokenStream, DeriveInput)> = vec![
            (
                quote!(),
                parse_quote!(
                    struct Missing;
                ),
            ),
            (
                quote!(""),
                parse_quote!(
                    struct Empty;
                ),
            ),
            (
                quote!("a", "b"),
                parse_quote!(
                    struct Dup;
                ),
            ),
            (
                quote!("agent.tuple"),
                parse_quote!(
                    struct Tuple(String);
                ),
            ),
            (
                quote!("agent.generic"),
                parse_quote!(
                    struct Generic<T> {
                        value: T,
                    }
                ),
            ),
            (
                quote!("agent.enum"),
                parse_quote!(
                    enum Bad {
                        A,
                    }
                ),
            ),
            (
                quote!("agent.bad_attr"),
                parse_quote!(
                    struct BadAttr {
                        #[cli(unknown = "x")]
                        value: String,
                    }
                ),
            ),
        ];
        for (args, item) in cases {
            assert!(Declaration::try_from((args, item, "::vmux_feature")).is_err());
        }
    }
}
