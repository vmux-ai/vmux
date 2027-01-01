use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{
    Data, DeriveInput, Expr, Fields, Ident, LitStr, Path, Token, Type, bracketed, parse_quote,
};

pub(crate) fn expand(args: TokenStream, input: DeriveInput) -> syn::Result<TokenStream> {
    let mut args = syn::parse2::<Args>(args)?;
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "page requires a unit struct",
        ));
    };
    if !matches!(data.fields, Fields::Unit) {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "page requires a unit struct",
        ));
    }
    let ident = &input.ident;
    let owner = &args.owner;
    let selector = match &args.selector {
        Some(selector) => quote!(Some(#selector)),
        None => quote!(None),
    };
    let states = &args.states;
    let events = &args.events;
    let permissions: Vec<_> = states
        .iter()
        .chain(events)
        .map(|state| quote!(<#state as ::vmux_api::BinEvent>::PERMISSION))
        .collect();
    let aliases = args.aliases.entries.clone();
    args.aliases.owner = Some(owner.clone());
    args.aliases.primary = args.selector.clone();
    args.aliases.permissions = permissions.clone();
    let (alias_url_for, alias_registrations) =
        <(TokenStream, Vec<TokenStream>)>::from(args.aliases);
    let native = args
        .native
        .map(|mut native| {
            native.owner = Some(owner.clone());
            native.aliases = aliases;
            native.permissions = permissions.clone();
            TokenStream::from(native)
        })
        .unwrap_or_default();
    Ok(quote! {
        #[allow(dead_code)]
        #input

        #[allow(unexpected_cfgs)]
        impl #ident {
            pub const PAGE_BINDINGS: &'static [::vmux_manifest::PageBindingRegistration] = &[
                ::vmux_manifest::PageBindingRegistration {
                    owner: || ::vmux_manifest::manifest::FeatureId(::core::any::TypeId::of::<#owner>()),
                    source: #owner::MANIFEST.source,
                    cache: #owner::MANIFEST.cache,
                    type_name: ::core::any::type_name::<#owner>,
                    selector: #selector,
                    states: &[#(#permissions),*],
                },
                #(#alias_registrations,)*
            ];

            pub fn url() -> &'static str {
                <&'static ::vmux_manifest::manifest::Page>::try_from(&Self::__vmux_binding())
                    .expect("valid page selector").url.as_str()
            }

            #alias_url_for

            fn __vmux_binding() -> ::vmux_manifest::PageBinding<#owner> {
                #(Self::__vmux_state::<#states>();)*
                #(Self::__vmux_event::<#events>();)*
                ::vmux_manifest::PageBinding::from((#owner::MANIFEST, #selector))
            }

            fn __vmux_state<S: ::vmux_api::UiState>() {}
            fn __vmux_event<E: ::vmux_api::HostEvent>() {}

            #[cfg(not(target_os = "ios"))]
            pub fn manifest() -> ::vmux_ecs::page::PageManifest {
                *<&'static ::vmux_ecs::page::PageManifest>::try_from(&Self::__vmux_binding())
                    .expect("valid page manifest")
            }

            #native
        }
    })
}

#[derive(Default)]
struct PageAliases {
    entries: Vec<LitStr>,
    owner: Option<Path>,
    primary: Option<LitStr>,
    permissions: Vec<TokenStream>,
}

impl Parse for PageAliases {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        input.parse::<Token![=]>()?;
        let content;
        bracketed!(content in input);
        Ok(Self {
            entries: Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?
                .into_iter()
                .collect(),
            owner: None,
            primary: None,
            permissions: Vec::new(),
        })
    }
}

impl From<PageAliases> for (TokenStream, Vec<TokenStream>) {
    fn from(aliases: PageAliases) -> Self {
        let Some(owner) = aliases.owner else {
            return (TokenStream::new(), Vec::new());
        };
        let permissions = &aliases.permissions;
        let registrations = aliases
            .entries
            .iter()
            .map(|alias| {
                quote! {
                    ::vmux_manifest::PageBindingRegistration {
                        owner: || ::vmux_manifest::manifest::FeatureId(::core::any::TypeId::of::<#owner>()),
                        source: #owner::MANIFEST.source,
                        cache: #owner::MANIFEST.cache,
                        type_name: ::core::any::type_name::<#owner>,
                        selector: Some(#alias),
                        states: &[#(#permissions),*],
                    }
                }
            })
            .collect();
        if aliases.entries.is_empty() {
            return (TokenStream::new(), registrations);
        }
        let primary_arm = aliases
            .primary
            .as_ref()
            .map(|primary| quote!(#primary => Self::url(),));
        let alias_arms: Vec<_> = aliases
            .entries
            .iter()
            .map(|alias| {
                quote! {
                    #alias => <&'static ::vmux_manifest::manifest::Page>::try_from(
                        &::vmux_manifest::PageBinding::from((#owner::MANIFEST, Some(#alias))),
                    ).expect("valid page alias selector").url.as_str(),
                }
            })
            .collect();
        let url_for = quote! {
            pub fn url_for(selector: &'static str) -> &'static str {
                match selector {
                    #primary_arm
                    #(#alias_arms)*
                    _ => panic!("unknown page selector: {selector}"),
                }
            }
        };
        (url_for, registrations)
    }
}

struct Args {
    owner: Path,
    selector: Option<LitStr>,
    aliases: PageAliases,
    states: Vec<Path>,
    events: Vec<Path>,
    native: Option<NativePage>,
}

struct NativePageBuilder {
    component: Option<Path>,
    placement: Placement,
    document_url: Option<Expr>,
    dom_group: Option<LitStr>,
    root_id: Option<LitStr>,
    root_class: Option<LitStr>,
    stylesheet: Option<LitStr>,
    html_attributes: Option<LitStr>,
    body_class: Option<LitStr>,
    reports_title: bool,
    favicon: bool,
    transparent: bool,
    owns_subtree: bool,
    takes: Option<Type>,
    reactive_takes: bool,
    claims: Option<Type>,
}

impl Default for NativePageBuilder {
    fn default() -> Self {
        Self {
            component: None,
            placement: Placement::Pane,
            document_url: None,
            dom_group: None,
            root_id: None,
            root_class: None,
            stylesheet: None,
            html_attributes: None,
            body_class: None,
            reports_title: true,
            favicon: true,
            transparent: false,
            owns_subtree: false,
            takes: None,
            reactive_takes: false,
            claims: None,
        }
    }
}

struct NativePage {
    component: Path,
    placement: Placement,
    document_url: Option<Expr>,
    dom_group: Option<LitStr>,
    root_id: LitStr,
    root_class: LitStr,
    stylesheet: LitStr,
    html_attributes: LitStr,
    body_class: LitStr,
    reports_title: bool,
    favicon: bool,
    transparent: bool,
    owns_subtree: bool,
    takes: Option<Type>,
    reactive_takes: bool,
    claims: Option<Type>,
    owner: Option<Path>,
    aliases: Vec<LitStr>,
    permissions: Vec<TokenStream>,
}

impl From<(NativePageBuilder, Path, Span)> for NativePage {
    fn from((builder, component, span): (NativePageBuilder, Path, Span)) -> Self {
        Self {
            component,
            placement: builder.placement,
            document_url: builder.document_url,
            dom_group: builder.dom_group,
            root_id: builder.root_id.unwrap_or_else(|| LitStr::new("main", span)),
            root_class: builder.root_class.unwrap_or_else(|| {
                LitStr::new("flex min-h-0 min-w-0 flex-1 flex-col", span)
            }),
            stylesheet: builder
                .stylesheet
                .unwrap_or_else(|| LitStr::new("./assets/index.css", span)),
            html_attributes: builder
                .html_attributes
                .unwrap_or_else(|| LitStr::new(r#"lang="en" class="h-full""#, span)),
            body_class: builder.body_class.unwrap_or_else(|| {
                LitStr::new(
                    "m-0 flex h-full min-h-0 flex-col overflow-hidden bg-background p-0 text-foreground antialiased",
                    span,
                )
            }),
            reports_title: builder.reports_title,
            favicon: builder.favicon,
            transparent: builder.transparent,
            owns_subtree: builder.owns_subtree,
            takes: builder.takes,
            reactive_takes: builder.reactive_takes,
            claims: builder.claims,
            owner: None,
            aliases: Vec::new(),
            permissions: Vec::new(),
        }
    }
}

impl Parse for Args {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut owner = None;
        let mut selector: Option<LitStr> = None;
        let mut aliases = PageAliases::default();
        let mut states = None;
        let mut events = Vec::new();
        let mut native = NativePageBuilder::default();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            match key.to_string().as_str() {
                "subtree" => native.owns_subtree = true,
                "preserve_title" => native.reports_title = false,
                "no_favicon" => native.favicon = false,
                "transparent" => native.transparent = true,
                "reactive_takes" => native.reactive_takes = true,
                "states" | "events" => {
                    input.parse::<Token![=]>()?;
                    let content;
                    bracketed!(content in input);
                    let list: Vec<Path> =
                        Punctuated::<Path, Token![,]>::parse_terminated(&content)?
                            .into_iter()
                            .collect();
                    if key == "states" {
                        states = Some(list);
                    } else {
                        events = list;
                    }
                }
                "aliases" => aliases = input.parse()?,
                other => {
                    input.parse::<Token![=]>()?;
                    match other {
                        "owner" => owner = Some(input.parse()?),
                        "page" => selector = Some(input.parse()?),
                        "placement" => native.placement = input.parse()?,
                        "component" => native.component = Some(input.parse()?),
                        "document_url" => native.document_url = Some(input.parse()?),
                        "dom_group" => native.dom_group = Some(input.parse()?),
                        "root_id" => native.root_id = Some(input.parse()?),
                        "root_class" => native.root_class = Some(input.parse()?),
                        "stylesheet" => native.stylesheet = Some(input.parse()?),
                        "html_attributes" => native.html_attributes = Some(input.parse()?),
                        "body_class" => native.body_class = Some(input.parse()?),
                        "takes" => native.takes = Some(input.parse()?),
                        "claims" => native.claims = Some(input.parse()?),
                        _ => return Err(syn::Error::new_spanned(key, "unknown page option")),
                    }
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        if !aliases.entries.is_empty() && selector.is_none() {
            return Err(input.error("aliases requires page = \"...\""));
        }
        let mut seen = Vec::new();
        if let Some(primary) = &selector {
            seen.push(primary.value());
        }
        for alias in &aliases.entries {
            let value = alias.value();
            if seen.contains(&value) {
                return Err(syn::Error::new_spanned(
                    alias,
                    "duplicate page selector in aliases",
                ));
            }
            seen.push(value);
        }
        if native.component.is_some() && states.is_none() {
            return Err(input.error("page requires states = [...]"));
        }
        if native.reactive_takes && native.takes.is_none() {
            return Err(input.error("reactive_takes requires takes = Type"));
        }
        let native = native
            .component
            .take()
            .map(|component| NativePage::from((native, component, input.span())));
        Ok(Self {
            owner: owner.unwrap_or_else(|| parse_quote!(crate::Feature)),
            selector,
            aliases,
            states: states.unwrap_or_default(),
            events,
            native,
        })
    }
}

impl From<NativePage> for TokenStream {
    fn from(native: NativePage) -> Self {
        let Some(owner) = &native.owner else {
            return TokenStream::new();
        };
        let component = &native.component;
        let document_url = match &native.document_url {
            Some(url) => quote!(Some(#url)),
            None => quote!(None),
        };
        let dom_group = match &native.dom_group {
            Some(group) => quote!(Some(#group)),
            None => quote!(None),
        };
        let (root_id, root_class, stylesheet) =
            (&native.root_id, &native.root_class, &native.stylesheet);
        let (html_attributes, body_class) = (&native.html_attributes, &native.body_class);
        let (reports_title, favicon, transparent, owns_subtree) = (
            native.reports_title,
            native.favicon,
            native.transparent,
            native.owns_subtree,
        );
        let template = quote! {
            ::vmux_page::Page {
                url: "", title: "", document_url: #document_url, reports_title: #reports_title,
                favicon: #favicon, component: #component, dom_group: #dom_group,
                root_id: #root_id, root_class: #root_class, stylesheet: #stylesheet,
                html_attributes: #html_attributes, body_class: #body_class,
                transparent: #transparent, owns_subtree: #owns_subtree, permissions: &[],
                contract: None,
            }
        };
        let permissions = &native.permissions;
        let permission_slice = quote!(&[#(#permissions),*][..]);
        let plugin = match native.placement {
            Placement::Layout => quote!(::vmux_page::PagePlugin::as_layout(Self::page())),
            Placement::Pane => quote!(::vmux_page::PagePlugin::in_pane(Self::page())),
            Placement::Modal => quote!(::vmux_page::PagePlugin::as_modal(Self::page())),
        };
        let plugin = match (&native.takes, native.reactive_takes) {
            (Some(takes), true) => quote!((#plugin).takes_reactive::<#takes>()),
            (Some(takes), false) => quote!((#plugin).takes::<#takes>()),
            _ => plugin,
        };
        let plugin = match &native.claims {
            Some(claims) => quote!((#plugin).claims::<#claims>()),
            None => plugin,
        };
        let plugin_body = if native.aliases.is_empty() {
            quote! {
                (#plugin).with_setup(|app| {
                    app.add_plugins(::vmux_manifest::BindingPlugin::pages(
                        Self::PAGE_BINDINGS,
                    ));
                })
            }
        } else {
            let alias_inits: Vec<_> = native
                .aliases
                .iter()
                .map(|alias| {
                    bind_page(
                        quote!(::vmux_manifest::PageBinding::from((#owner::MANIFEST, Some(#alias)))),
                        &template,
                        &permission_slice,
                    )
                })
                .collect();
            quote! {
                static ALIAS_PAGES: ::std::sync::OnceLock<::std::vec::Vec<::vmux_page::Page>> =
                    ::std::sync::OnceLock::new();
                let alias_pages = ALIAS_PAGES.get_or_init(|| ::std::vec![#(#alias_inits),*]);
                let mut plugin = #plugin;
                for alias in alias_pages {
                    plugin = plugin.with_alias(alias);
                }
                plugin.with_setup(|app| {
                    app.add_plugins(::vmux_manifest::BindingPlugin::pages(
                        Self::PAGE_BINDINGS,
                    ));
                })
            }
        };
        let main_init = bind_page(quote!(Self::__vmux_binding()), &template, &permission_slice);
        quote! {
            pub fn page() -> &'static ::vmux_page::Page {
                static PAGE: ::std::sync::OnceLock<::vmux_page::Page> = ::std::sync::OnceLock::new();
                PAGE.get_or_init(|| #main_init)
            }

            #[cfg(not(target_os = "ios"))]
            pub fn plugin() -> ::vmux_page::PagePlugin { #plugin_body }
        }
    }
}

fn bind_page(
    binding: TokenStream,
    template: &TokenStream,
    permissions: &TokenStream,
) -> TokenStream {
    quote! {{
        let __vmux_binding = #binding;
        ::vmux_manifest::ValidPageBinding::try_from((&__vmux_binding, #permissions))
            .expect("valid page binding");
        let __vmux_declaration = <&'static ::vmux_manifest::manifest::Page>::try_from(&__vmux_binding)
            .expect("valid page declaration");
        let __vmux_permissions = <&'static [&'static str]>::try_from(&__vmux_binding)
            .expect("valid page permissions");
        let mut __vmux_page = #template;
        __vmux_page.url = __vmux_declaration.url.as_str();
        __vmux_page.title = __vmux_declaration.title.as_str();
        __vmux_page.permissions = __vmux_permissions;
        __vmux_page.owns_subtree |= __vmux_declaration.owns_subtree;
        if __vmux_page.document_url.is_none() && !__vmux_declaration.manifest_url.is_empty() {
            __vmux_page.document_url = Some(__vmux_declaration.manifest_url.as_str());
        }
        __vmux_page
    }}
}

enum Placement {
    Layout,
    Pane,
    Modal,
}

impl Parse for Placement {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let value: Ident = input.parse()?;
        match value.to_string().as_str() {
            "layout" => Ok(Self::Layout),
            "pane" => Ok(Self::Pane),
            "modal" => Ok(Self::Modal),
            _ => Err(syn::Error::new_spanned(
                value,
                "placement must be layout, pane, or modal",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;
    use syn::parse_quote;

    #[test]
    fn expands_page_bindings_without_inventory_and_wires_plugin_setup() {
        let input: DeriveInput = parse_quote! {
            pub(crate) struct SamplePage;
        };
        let output = expand(
            quote!(
                page = "main",
                aliases = ["alt"],
                component = Page,
                states = [SampleUiState]
            ),
            input,
        )
        .unwrap()
        .to_string();

        assert!(output.contains("pub const PAGE_BINDINGS"));
        assert!(output.contains("PageBindingRegistration {"));
        assert!(output.contains("selector : Some (\"main\")"));
        assert!(output.contains("selector : Some (\"alt\")"));
        assert!(output.contains("with_setup"));
        assert!(output.contains("BindingPlugin :: pages"));
        assert!(!output.contains("FeatureBindingAppExt"));
        assert!(!output.contains("inventory"));
    }

    #[test]
    fn expands_host_marker_page_bindings_without_inventory() {
        let input: DeriveInput = parse_quote! {
            pub struct HostMarker;
        };
        let output = expand(quote!(owner = Feature), input).unwrap().to_string();

        assert!(output.contains("pub const PAGE_BINDINGS"));
        assert!(output.contains("PageBindingRegistration {"));
        assert!(output.contains("selector : None"));
        assert!(!output.contains("inventory"));
    }
}
