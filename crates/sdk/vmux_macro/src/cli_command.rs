use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{
    Attribute, Data, DeriveInput, Fields, GenericArgument, Ident, LitStr, Path, PathArguments,
    Token, Type,
};

pub(crate) struct Declaration {
    item: DeriveInput,
    command: LitStr,
    crate_path: Path,
}

impl Declaration {
    pub(crate) fn parse(
        args: TokenStream,
        item: DeriveInput,
        default_crate: &str,
    ) -> syn::Result<Self> {
        if !item.generics.params.is_empty() || item.generics.where_clause.is_some() {
            return Err(syn::Error::new_spanned(
                &item.generics,
                "#[cli_command] cannot be used on a generic struct",
            ));
        }
        match &item.data {
            Data::Struct(data) if matches!(&data.fields, Fields::Unit | Fields::Named(_)) => {}
            _ => {
                return Err(syn::Error::new_spanned(
                    &item,
                    "#[cli_command] applies to a unit or named-field struct",
                ));
            }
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
        CommandFields(&item).validate()?;
        Ok(Self {
            item,
            command,
            crate_path,
        })
    }

    pub(crate) fn expand(&self) -> syn::Result<TokenStream> {
        let mut emitted = self.item.clone();
        let body = CommandFieldsBuilder {
            input: &mut emitted,
            crate_path: &self.crate_path,
        }
        .build_body()?;
        let ident = &emitted.ident;
        let command = &self.command;
        let crate_path = &self.crate_path;

        Ok(quote! {
            #emitted

            impl ::core::convert::TryFrom<&::vmux_ecs::cli::CliInvocation> for #ident {
                type Error = #crate_path::cli::CliCommandParseError;

                fn try_from(
                    invocation: &::vmux_ecs::cli::CliInvocation,
                ) -> ::core::result::Result<Self, Self::Error> {
                    #body
                }
            }

            impl #crate_path::cli::CliCommandInput for #ident {
                const COMMAND: &'static str = #command;
                const REGISTRATION: #crate_path::cli::CliCommandRegistration =
                    #crate_path::cli::CliCommandRegistration {
                        command: #command,
                        insert: <Self as #crate_path::cli::CliCommandInput>::insert_parsed,
                    };

                fn parse_invocation(
                    invocation: &::vmux_ecs::cli::CliInvocation,
                ) -> ::core::result::Result<Self, #crate_path::cli::CliCommandParseError> {
                    <Self as ::core::convert::TryFrom<&::vmux_ecs::cli::CliInvocation>>::try_from(
                        invocation,
                    )
                }
            }
        })
    }
}

struct CommandFields<'a>(&'a DeriveInput);

impl CommandFields<'_> {
    fn validate(&self) -> syn::Result<()> {
        let Data::Struct(data) = &self.0.data else {
            return Ok(());
        };
        let Fields::Named(fields) = &data.fields else {
            return Ok(());
        };
        for field in &fields.named {
            let _ = FieldArg::extract(&field.attrs)?;
        }
        Ok(())
    }
}

struct CommandFieldsBuilder<'a> {
    input: &'a mut DeriveInput,
    crate_path: &'a Path,
}

impl CommandFieldsBuilder<'_> {
    fn build_body(self) -> syn::Result<TokenStream> {
        let Data::Struct(data) = &mut self.input.data else {
            unreachable!()
        };
        match &mut data.fields {
            Fields::Unit => Ok(quote! {
                let _ = invocation;
                ::core::result::Result::Ok(Self)
            }),
            Fields::Named(fields) => {
                let mut inits = Vec::with_capacity(fields.named.len());
                for field in &mut fields.named {
                    let ident = field.ident.clone().expect("named field has ident");
                    let arg_name = match FieldArg::extract(&field.attrs)? {
                        Some(override_name) => override_name,
                        None => LitStr::new(&ident.to_string(), ident.span()),
                    };
                    field.attrs.retain(|attr| !attr.path().is_ident("cli"));
                    let expr = FieldArg::parse_expr(&field.ty, &arg_name, self.crate_path);
                    inits.push(quote! { #ident: #expr });
                }
                Ok(quote! {
                    ::core::result::Result::Ok(Self {
                        #(#inits,)*
                    })
                })
            }
            Fields::Unnamed(_) => unreachable!(),
        }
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

impl FieldArg {
    fn extract(attrs: &[Attribute]) -> syn::Result<Option<LitStr>> {
        let mut found = None;
        for attr in attrs {
            if !attr.path().is_ident("cli") {
                continue;
            }
            let parsed: Self = attr.parse_args()?;
            if found.is_some() {
                return Err(syn::Error::new_spanned(
                    attr,
                    "duplicate #[cli(...)] attribute",
                ));
            }
            found = Some(parsed.arg);
        }
        Ok(found)
    }

    fn parse_expr(ty: &Type, arg_name: &LitStr, crate_path: &Path) -> TokenStream {
        if Self::is_path_ident(ty, "bool") {
            return quote! { ::vmux_ecs::cli::CliFlag::from((invocation, #arg_name)).0 };
        }
        let arg = quote! { ::vmux_ecs::cli::CliArgValue::from((invocation, #arg_name)).0 };
        let err = quote! { #crate_path::cli::CliCommandParseError };
        if Self::is_path_ident(ty, "String") {
            return quote! { #arg.map(::std::string::ToString::to_string).ok_or(#err::MissingArgument(#arg_name))? };
        }
        if let Some(inner) = Self::single_type_arg(ty, "Option") {
            if Self::is_path_ident(inner, "String") {
                return quote! { #arg.map(::std::string::ToString::to_string) };
            }
            return quote! {
                match #arg {
                    ::core::option::Option::Some(raw) => ::core::option::Option::Some(
                        raw.parse::<#inner>().map_err(|_| #err::InvalidValue { argument: #arg_name, value: raw.to_string() })?,
                    ),
                    ::core::option::Option::None => ::core::option::Option::None,
                }
            };
        }
        if let Some(inner) = Self::single_type_arg(ty, "Vec")
            && Self::is_path_ident(inner, "String")
        {
            return quote! {
                ::vmux_ecs::cli::CliArgValues::from((invocation, #arg_name))
                    .0.into_iter().map(::std::string::ToString::to_string).collect()
            };
        }
        quote! {{
            let raw = #arg.ok_or(#err::MissingArgument(#arg_name))?;
            raw.parse::<#ty>().map_err(|_| #err::InvalidValue { argument: #arg_name, value: raw.to_string() })?
        }}
    }

    fn is_path_ident(ty: &Type, name: &str) -> bool {
        let Type::Path(path) = ty else {
            return false;
        };
        if path.qself.is_some() {
            return false;
        }
        path.path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == name && segment.arguments.is_empty())
    }

    fn single_type_arg<'a>(ty: &'a Type, wrapper: &str) -> Option<&'a Type> {
        let Type::Path(path) = ty else {
            return None;
        };
        if path.qself.is_some() {
            return None;
        }
        let segment = path.path.segments.last()?;
        if segment.ident != wrapper {
            return None;
        }
        let PathArguments::AngleBracketed(args) = &segment.arguments else {
            return None;
        };
        if args.args.len() != 1 {
            return None;
        }
        match args.args.first()? {
            GenericArgument::Type(inner) => Some(inner),
            _ => None,
        }
    }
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
        let unit_out = Declaration::parse(quote!("agent.bookmark.list"), unit, "::vmux_feature")
            .unwrap()
            .expand()
            .unwrap()
            .to_string();
        assert!(unit_out.contains("const COMMAND : & 'static str = \"agent.bookmark.list\""));
        assert!(unit_out.contains("TryFrom < & :: vmux_ecs :: cli :: CliInvocation >"));
        assert!(
            unit_out
                .contains("const REGISTRATION : :: vmux_feature :: cli :: CliCommandRegistration")
        );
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
        let named_out = Declaration::parse(quote!("agent.sample"), named, "::vmux_feature")
            .unwrap()
            .expand()
            .unwrap()
            .to_string();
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
            assert!(Declaration::parse(args, item, "::vmux_feature").is_err());
        }
    }
}
