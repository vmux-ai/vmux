use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Ident, ItemFn, LitStr, Path, Token, bracketed};

pub(crate) fn expand(
    args: TokenStream,
    func: ItemFn,
    page_crate: &str,
    api_crate: &str,
) -> syn::Result<TokenStream> {
    let args = syn::parse2::<FnPageArgs>(args)?;
    let page_path = syn::parse_str::<Path>(page_crate)?;
    let api_path = syn::parse_str::<Path>(api_crate)?;
    let ident = &func.sig.ident;
    let vis = &func.vis;
    let url = &args.url;
    let title_field = args.title.as_ref().map(|title| quote!(title: #title,));
    let subtree_field = args.subtree.then(|| quote!(owns_subtree: true,));
    let favicon_field = args.no_favicon.then(|| quote!(favicon: false,));
    let mut perms: Vec<TokenStream> = Vec::new();
    for state in &args.states {
        perms.push(quote!(<#state as #api_path::BinEvent>::PERMISSION));
    }
    for event in &args.events {
        perms.push(quote!(<#event as #api_path::BinEvent>::PERMISSION));
    }
    for perm in &args.permissions {
        perms.push(quote!(#perm));
    }
    let permissions_field = (!perms.is_empty()).then(|| quote!(permissions: &[#(#perms),*],));
    let page_expr = quote!(#page_path::Page {
        url: #url,
        component: #ident,
        #title_field
        #subtree_field
        #favicon_field
        #permissions_field
        ..#page_path::Page::DEFAULT
    });
    Ok(quote! {
        #[allow(non_snake_case)]
        #func

        #[allow(non_camel_case_types)]
        #vis enum #ident {}

        impl #ident {
            pub const PAGE: &'static #page_path::Page = &#page_expr;
        }
    })
}

struct FnPageArgs {
    url: LitStr,
    title: Option<LitStr>,
    states: Vec<Path>,
    events: Vec<Path>,
    permissions: Vec<LitStr>,
    subtree: bool,
    no_favicon: bool,
}

impl Parse for FnPageArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut url = None;
        let mut title = None;
        let mut states = Vec::new();
        let mut events = Vec::new();
        let mut permissions = Vec::new();
        let mut subtree = false;
        let mut no_favicon = false;
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            match key.to_string().as_str() {
                "url" => {
                    input.parse::<Token![=]>()?;
                    url = Some(input.parse()?);
                }
                "title" => {
                    input.parse::<Token![=]>()?;
                    title = Some(input.parse()?);
                }
                "states" => {
                    input.parse::<Token![=]>()?;
                    let content;
                    bracketed!(content in input);
                    states = Punctuated::<Path, Token![,]>::parse_terminated(&content)?
                        .into_iter()
                        .collect();
                }
                "events" => {
                    input.parse::<Token![=]>()?;
                    let content;
                    bracketed!(content in input);
                    events = Punctuated::<Path, Token![,]>::parse_terminated(&content)?
                        .into_iter()
                        .collect();
                }
                "permissions" => {
                    input.parse::<Token![=]>()?;
                    let content;
                    bracketed!(content in input);
                    permissions = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?
                        .into_iter()
                        .collect();
                }
                "subtree" => subtree = true,
                "no_favicon" => no_favicon = true,
                other => {
                    return Err(syn::Error::new_spanned(
                        key,
                        format!("unknown #[page] function argument `{other}`"),
                    ));
                }
            }
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }
        let url = url.ok_or_else(|| input.error("#[page] on a function requires url = \"...\""))?;
        Ok(Self {
            url,
            title,
            states,
            events,
            permissions,
            subtree,
            no_favicon,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fn_page_expands_component_and_static_page_impl() {
        let func: ItemFn =
            syn::parse_str("pub fn TodoPageView() -> Element { rsx! { main { \"Todo\" } } }")
                .unwrap();
        let args: TokenStream = quote!(
            url = "app://todo/",
            title = "Todo",
            states = [TodoUiState],
            events = [AddTodo],
            subtree
        );
        let expanded = expand(args, func, "::vmux_page", "::vmux_api")
            .unwrap()
            .to_string();
        assert!(expanded.contains("allow (non_snake_case)"));
        assert!(!expanded.contains(":: dioxus :: prelude :: component"));
        assert!(expanded.contains("pub enum TodoPageView"));
        assert!(expanded.contains("impl TodoPageView"));
        assert!(expanded.contains("pub const PAGE : & 'static :: vmux_page :: Page"));
        assert!(expanded.contains("url : \"app://todo/\""));
        assert!(expanded.contains("component : TodoPageView"));
        assert!(expanded.contains("title : \"Todo\""));
        assert!(expanded.contains("owns_subtree : true"));
        assert!(expanded.contains(".. :: vmux_page :: Page :: DEFAULT"));
        assert!(expanded.contains("TodoUiState as :: vmux_api :: BinEvent"));
        assert!(expanded.contains("AddTodo as :: vmux_api :: BinEvent"));
    }
}
