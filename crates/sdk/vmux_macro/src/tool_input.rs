use crate::case::to_snake_case;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, LitStr};

pub(crate) fn expand(input: DeriveInput) -> syn::Result<TokenStream> {
    let ident = &input.ident;
    let mut name = ident.to_string();
    for suffix in ["Args", "Input", "Tool"] {
        if let Some(value) = name.strip_suffix(suffix) {
            name = value.to_string();
            break;
        }
    }
    let name = LitStr::new(&to_snake_case(&name), ident.span());
    let (impl_generics, type_generics, where_clause) = input.generics.split_for_impl();

    Ok(quote! {
        #input

        impl #impl_generics ::vmux_tool::ToolInput for #ident #type_generics #where_clause {
            const NAME: &'static str = #name;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn expands_tool_input_without_inventory() {
        let input: DeriveInput = parse_quote! {
            #[derive(Component, Deserialize)]
            struct OpenPageTool {
                url: String,
            }
        };
        let output = expand(input).unwrap().to_string();

        assert!(output.contains("impl :: vmux_tool :: ToolInput for OpenPageTool"));
        assert!(output.contains("const NAME : & 'static str = \"open_page\""));
        assert!(!output.contains("inventory"));
    }
}
