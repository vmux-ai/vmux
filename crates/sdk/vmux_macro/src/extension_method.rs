use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{Data, DeriveInput, Fields, Ident, LitStr, Token};

struct MethodArgs {
    namespace: LitStr,
    method: LitStr,
    positional: bool,
    error_code: LitStr,
}

impl Parse for MethodArgs {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let full: LitStr = input.parse()?;
        let raw = full.value();
        let Some((namespace, method)) = raw.rsplit_once('.') else {
            return Err(syn::Error::new(
                full.span(),
                "extension method must be formatted as \"<namespace>.<method>\"",
            ));
        };
        if namespace.is_empty() || method.is_empty() {
            return Err(syn::Error::new(
                full.span(),
                "extension method namespace and method must both be non-empty",
            ));
        }
        let mut positional = false;
        let mut error_code = LitStr::new("invalid_arguments", full.span());
        while !input.is_empty() {
            input.parse::<Token![,]>()?;
            if input.is_empty() {
                break;
            }
            let key: Ident = input.parse()?;
            if key == "positional" {
                positional = true;
            } else if key == "error_code" {
                input.parse::<Token![=]>()?;
                error_code = input.parse()?;
            } else {
                return Err(syn::Error::new(
                    key.span(),
                    "unknown option; expected `positional` or `error_code = \"...\"`",
                ));
            }
        }
        Ok(Self {
            namespace: LitStr::new(namespace, full.span()),
            method: LitStr::new(method, full.span()),
            positional,
            error_code,
        })
    }
}

pub(crate) fn expand(args: TokenStream, input: DeriveInput) -> syn::Result<TokenStream> {
    let args: MethodArgs = syn::parse2(args)?;
    let ident = &input.ident;
    let positional_fields = if args.positional {
        let Data::Struct(data) = &input.data else {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "positional extension method must be a struct with named fields",
            ));
        };
        let Fields::Named(fields) = &data.fields else {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "positional extension method must use named fields",
            ));
        };
        let mut names = Vec::with_capacity(fields.named.len());
        for field in &fields.named {
            let Some(field_ident) = &field.ident else {
                continue;
            };
            names.push(LitStr::new(&field_ident.to_string(), field_ident.span()));
        }
        names
    } else {
        Vec::new()
    };
    let namespace = args.namespace;
    let method = args.method;
    let error_code = args.error_code;
    let (impl_generics, type_generics, where_clause) = input.generics.split_for_impl();

    Ok(quote! {
        #input

        impl #impl_generics ::vmux_extension::ExtensionMethod for #ident #type_generics #where_clause {
            const NAMESPACE: &'static str = #namespace;
            const METHOD: &'static str = #method;
            const POSITIONAL_FIELDS: &'static [&'static str] = &[#(#positional_fields),*];
            const INVALID_ARGUMENT_CODE: &'static str = #error_code;
            const REGISTRATION: ::vmux_extension::ExtensionMethodRegistration =
                ::vmux_extension::ExtensionMethodRegistration {
                    namespace: #namespace,
                    method: #method,
                };
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    #[test]
    fn expands_object_method_with_registration_constant() {
        let input: DeriveInput = syn::parse2(quote! {
            #[derive(Component, Deserialize)]
            struct TabsQueryMethod {
                active: Option<bool>,
            }
        })
        .unwrap();
        let output = expand(quote!("tabs.query"), input).unwrap().to_string();
        assert!(output.contains("NAMESPACE : & 'static str = \"tabs\""));
        assert!(output.contains("METHOD : & 'static str = \"query\""));
        assert!(output.contains("POSITIONAL_FIELDS : & 'static [& 'static str] = & []"));
        assert!(output.contains("INVALID_ARGUMENT_CODE : & 'static str = \"invalid_arguments\""));
        assert!(
            output
                .contains("const REGISTRATION : :: vmux_extension :: ExtensionMethodRegistration")
        );
        assert!(!output.contains("inventory"));
    }

    #[test]
    fn expands_positional_method_with_custom_error_code() {
        let input: DeriveInput = syn::parse2(quote! {
            #[derive(Component, Deserialize)]
            struct TabsGetMethod {
                tab_id: i32,
            }
        })
        .unwrap();
        let output = expand(
            quote!("tabs.get", positional, error_code = "invalid_argument"),
            input,
        )
        .unwrap()
        .to_string();
        assert!(output.contains("POSITIONAL_FIELDS : & 'static [& 'static str] = & [\"tab_id\"]"));
        assert!(output.contains("INVALID_ARGUMENT_CODE : & 'static str = \"invalid_argument\""));
    }

    #[test]
    fn rejects_method_without_namespace_dot_separator() {
        let input: DeriveInput = syn::parse2(quote! {
            struct BadMethod {}
        })
        .unwrap();
        assert!(expand(quote!("query"), input).is_err());
    }
}
