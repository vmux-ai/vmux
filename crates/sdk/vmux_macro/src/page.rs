use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{
    Data, DeriveInput, Expr, Fields, Ident, LitStr, Path, Token, Type, bracketed, parse_quote,
};

pub(crate) fn expand(args: TokenStream, input: DeriveInput) -> syn::Result<TokenStream> {
    let args = syn::parse2::<Args>(args)?;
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
    Ok(args.expand(input))
}

struct PageAliases(Vec<LitStr>);

impl PageAliases {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        input.parse::<Token![=]>()?;
        let content;
        bracketed!(content in input);
        Ok(Self(
            Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?
                .into_iter()
                .collect(),
        ))
    }

    fn url_for(&self, owner: &Path, primary: Option<&LitStr>) -> TokenStream {
        if self.0.is_empty() {
            return TokenStream::new();
        }
        let primary_arm = primary.map(|primary| quote!(#primary => Self::url(),));
        let alias_arms: Vec<_> = self
            .0
            .iter()
            .map(|alias| {
                quote! {
                    #alias => ::vmux_feature::FeaturePageBinding::new(#owner::MANIFEST, Some(#alias))
                        .declaration()
                        .expect("valid page alias selector")
                        .url
                        .as_str(),
                }
            })
            .collect();
        quote! {
            pub fn url_for(selector: &'static str) -> &'static str {
                match selector {
                    #primary_arm
                    #(#alias_arms)*
                    _ => panic!("unknown page selector: {selector}"),
                }
            }
        }
    }

    fn registrations(&self, owner: &Path, permissions: &[TokenStream]) -> Vec<TokenStream> {
        self.0
            .iter()
            .map(|alias| {
                quote! {
                    ::vmux_feature::PageBindingRegistration::of(#owner::MANIFEST, Some(#alias), &[#(#permissions),*])
                }
            })
            .collect()
    }
    fn validate(&self, primary: Option<&LitStr>, input: ParseStream<'_>) -> syn::Result<()> {
        if !self.0.is_empty() && primary.is_none() {
            return Err(input.error("aliases requires page = \"...\""));
        }
        let mut seen = Vec::new();
        if let Some(primary) = primary {
            seen.push(primary.value());
        }
        for alias in &self.0 {
            let value = alias.value();
            if seen.contains(&value) {
                return Err(syn::Error::new_spanned(
                    alias,
                    "duplicate page selector in aliases",
                ));
            }
            seen.push(value);
        }
        Ok(())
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

impl NativePageBuilder {
    fn parse_flag(&mut self, name: &str) -> bool {
        match name {
            "subtree" => self.owns_subtree = true,
            "preserve_title" => self.reports_title = false,
            "no_favicon" => self.favicon = false,
            "transparent" => self.transparent = true,
            "reactive_takes" => self.reactive_takes = true,
            _ => return false,
        }
        true
    }

    fn parse_value(&mut self, name: &str, input: ParseStream<'_>) -> syn::Result<bool> {
        match name {
            "placement" => self.placement = Placement::parse(input)?,
            "component" => self.component = Some(input.parse()?),
            "document_url" => self.document_url = Some(input.parse()?),
            "dom_group" => self.dom_group = Some(input.parse()?),
            "root_id" => self.root_id = Some(input.parse()?),
            "root_class" => self.root_class = Some(input.parse()?),
            "stylesheet" => self.stylesheet = Some(input.parse()?),
            "html_attributes" => self.html_attributes = Some(input.parse()?),
            "body_class" => self.body_class = Some(input.parse()?),
            "takes" => self.takes = Some(input.parse()?),
            "claims" => self.claims = Some(input.parse()?),
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn build(self, has_states: bool, input: ParseStream<'_>) -> syn::Result<Option<NativePage>> {
        if self.component.is_some() && !has_states {
            return Err(input.error("page requires states = [...]"));
        }
        if self.reactive_takes && self.takes.is_none() {
            return Err(input.error("reactive_takes requires takes = Type"));
        }
        let span = input.span();
        Ok(self.component.map(|component| NativePage {
            component,
            placement: self.placement,
            document_url: self.document_url,
            dom_group: self.dom_group,
            root_id: self.root_id.unwrap_or_else(|| LitStr::new("main", span)),
            root_class: self.root_class.unwrap_or_else(|| {
                LitStr::new("flex min-h-0 min-w-0 flex-1 flex-col", span)
            }),
            stylesheet: self
                .stylesheet
                .unwrap_or_else(|| LitStr::new("./assets/index.css", span)),
            html_attributes: self
                .html_attributes
                .unwrap_or_else(|| LitStr::new(r#"lang="en" class="h-full""#, span)),
            body_class: self.body_class.unwrap_or_else(|| {
                LitStr::new(
                    "m-0 flex h-full min-h-0 flex-col overflow-hidden bg-background p-0 text-foreground antialiased",
                    span,
                )
            }),
            reports_title: self.reports_title,
            favicon: self.favicon,
            transparent: self.transparent,
            owns_subtree: self.owns_subtree,
            takes: self.takes,
            reactive_takes: self.reactive_takes,
            claims: self.claims,
        }))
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
}

impl Parse for Args {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut owner = None;
        let mut selector: Option<LitStr> = None;
        let mut aliases = PageAliases(Vec::new());
        let mut states = None;
        let mut events = Vec::new();
        let mut native = NativePageBuilder::default();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            let name = key.to_string();
            if !native.parse_flag(&name) {
                match name.as_str() {
                    "states" => states = Some(Self::paths(input)?),
                    "events" => events = Self::paths(input)?,
                    "aliases" => aliases = PageAliases::parse(input)?,
                    _ => {
                        input.parse::<Token![=]>()?;
                        match name.as_str() {
                            "owner" => owner = Some(input.parse()?),
                            "page" => selector = Some(input.parse()?),
                            _ if native.parse_value(&name, input)? => {}
                            _ => return Err(syn::Error::new_spanned(key, "unknown page option")),
                        }
                    }
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        aliases.validate(selector.as_ref(), input)?;
        let native = native.build(states.is_some(), input)?;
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

impl Args {
    fn paths(input: ParseStream<'_>) -> syn::Result<Vec<Path>> {
        input.parse::<Token![=]>()?;
        let content;
        bracketed!(content in input);
        Ok(Punctuated::<Path, Token![,]>::parse_terminated(&content)?
            .into_iter()
            .collect())
    }

    fn expand(self, input: DeriveInput) -> TokenStream {
        let ident = &input.ident;
        let owner = &self.owner;
        let selector = match &self.selector {
            Some(selector) => quote!(Some(#selector)),
            None => quote!(None),
        };
        let states = &self.states;
        let events = &self.events;
        let permissions: Vec<_> = states
            .iter()
            .chain(events)
            .map(|state| quote!(<#state as ::vmux_api::BinEvent>::PERMISSION))
            .collect();
        let alias_url_for = self.aliases.url_for(owner, self.selector.as_ref());
        let native = self
            .native
            .as_ref()
            .map(|native| native.expand(owner, &self.aliases.0, &permissions))
            .unwrap_or_default();
        let alias_registrations = self.aliases.registrations(owner, &permissions);
        quote! {
            #[allow(dead_code)]
            #input

            #[allow(unexpected_cfgs)]
            impl #ident {
                pub const PAGE_BINDINGS: &'static [::vmux_feature::PageBindingRegistration] = &[
                    ::vmux_feature::PageBindingRegistration::of(#owner::MANIFEST, #selector, &[#(#permissions),*]),
                    #(#alias_registrations,)*
                ];

                pub fn url() -> &'static str {
                    Self::__vmux_binding().declaration().expect("valid page selector").url.as_str()
                }

                #alias_url_for

                fn __vmux_binding() -> ::vmux_feature::FeaturePageBinding<#owner> {
                    #(Self::__vmux_state::<#states>();)*
                    #(Self::__vmux_event::<#events>();)*
                    ::vmux_feature::FeaturePageBinding::new(#owner::MANIFEST, #selector)
                }

                fn __vmux_state<S: ::vmux_api::UiState>() {}
                fn __vmux_event<E: ::vmux_api::HostEvent>() {}

                #[cfg(not(target_os = "ios"))]
                pub fn manifest() -> ::vmux_ecs::page::PageManifest {
                    *Self::__vmux_binding().manifest().expect("valid page manifest")
                }

                #native
            }
        }
    }
}

impl NativePage {
    fn expand(&self, owner: &Path, aliases: &[LitStr], permissions: &[TokenStream]) -> TokenStream {
        let component = &self.component;
        let document_url = match &self.document_url {
            Some(url) => quote!(Some(#url)),
            None => quote!(None),
        };
        let dom_group = match &self.dom_group {
            Some(group) => quote!(Some(#group)),
            None => quote!(None),
        };
        let (root_id, root_class, stylesheet) = (&self.root_id, &self.root_class, &self.stylesheet);
        let (html_attributes, body_class) = (&self.html_attributes, &self.body_class);
        let (reports_title, favicon, transparent, owns_subtree) = (
            self.reports_title,
            self.favicon,
            self.transparent,
            self.owns_subtree,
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
        let permission_slice = quote!(&[#(#permissions),*]);
        let plugin = self.plugin();
        let plugin_body = if aliases.is_empty() {
            quote! {
                (#plugin).with_setup(|app| {
                    app.add_plugins(::vmux_feature::FeatureBindingPlugin::pages(
                        Self::PAGE_BINDINGS,
                    ));
                })
            }
        } else {
            let alias_inits: Vec<_> = aliases
                .iter()
                .map(|alias| {
                    bind_page(
                        quote!(::vmux_feature::FeaturePageBinding::new(#owner::MANIFEST, Some(#alias))),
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
                    app.add_plugins(::vmux_feature::FeatureBindingPlugin::pages(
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

    fn plugin(&self) -> TokenStream {
        let plugin = match self.placement {
            Placement::Layout => quote!(::vmux_page::PagePlugin::as_layout(Self::page())),
            Placement::Pane => quote!(::vmux_page::PagePlugin::in_pane(Self::page())),
            Placement::Modal => quote!(::vmux_page::PagePlugin::as_modal(Self::page())),
        };
        let plugin = match (&self.takes, self.reactive_takes) {
            (Some(takes), true) => quote!((#plugin).takes_reactive::<#takes>()),
            (Some(takes), false) => quote!((#plugin).takes::<#takes>()),
            _ => plugin,
        };
        match &self.claims {
            Some(claims) => quote!((#plugin).claims::<#claims>()),
            None => plugin,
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
        __vmux_binding
            .validate(#permissions)
            .expect("valid page binding");
        let __vmux_declaration = __vmux_binding
            .declaration()
            .expect("valid page declaration");
        let __vmux_permissions = __vmux_binding
            .permissions()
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

impl Placement {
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
        assert!(output.contains(
            "PageBindingRegistration :: of (crate :: Feature :: MANIFEST , Some (\"main\")"
        ));
        assert!(output.contains(
            "PageBindingRegistration :: of (crate :: Feature :: MANIFEST , Some (\"alt\")"
        ));
        assert!(output.contains("with_setup"));
        assert!(output.contains("FeatureBindingPlugin :: pages"));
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
        assert!(
            output.contains("PageBindingRegistration :: of (Feature :: MANIFEST , None , & [])")
        );
        assert!(!output.contains("inventory"));
    }
}
