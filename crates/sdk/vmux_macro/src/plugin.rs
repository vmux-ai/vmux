use proc_macro2::TokenStream;
use quote::quote;
use syn::parenthesized;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Data, DeriveInput, Ident, Path, PathArguments, Token, Type};

pub(crate) struct PluginPaths {
    pub(crate) app: Path,
    pub(crate) ecs: Path,
    pub(crate) job: Path,
}

impl PluginPaths {
    pub(crate) fn direct() -> Self {
        Self {
            app: syn::parse_quote!(::bevy_app),
            ecs: syn::parse_quote!(::vmux_ecs),
            job: syn::parse_quote!(::vmux_job),
        }
    }

    pub(crate) fn sdk() -> Self {
        Self {
            app: syn::parse_quote!(::vmux_sdk::bevy::app),
            ecs: syn::parse_quote!(::vmux_sdk::ecs),
            job: syn::parse_quote!(::vmux_sdk::job),
        }
    }
}

pub(crate) struct Declaration {
    item: DeriveInput,
    args: Arguments,
    paths: PluginPaths,
}

impl Declaration {
    pub(crate) fn parse(
        args: TokenStream,
        item: DeriveInput,
        paths: PluginPaths,
    ) -> syn::Result<Self> {
        if !matches!(item.data, Data::Struct(_)) {
            return Err(syn::Error::new_spanned(
                &item,
                "#[plugin] applies to a struct",
            ));
        }
        let args = syn::parse2::<Arguments>(args)?;
        if args.is_empty() {
            return Err(syn::Error::new_spanned(
                &item,
                "#[plugin] requires at least one clause or `configure`",
            ));
        }
        Ok(Self { item, args, paths })
    }

    pub(crate) fn expand(&self) -> TokenStream {
        let item = &self.item;
        let name = &item.ident;
        let app_crate = &self.paths.app;
        let (impl_generics, ty_generics, where_clause) = item.generics.split_for_impl();
        let statements = self.paths.build_statements(&self.args);
        let unique = self
            .args
            .non_unique
            .then(|| {
                quote!(
                    fn is_unique(&self) -> bool {
                        false
                    }
                )
            })
            .unwrap_or_default();
        quote! {
            #item
            impl #impl_generics #app_crate::Plugin for #name #ty_generics #where_clause {
                fn build(&self, app: &mut #app_crate::App) { #(#statements)* }
                #unique
            }
        }
    }
}

impl PluginPaths {
    fn build_statements(&self, args: &Arguments) -> Vec<TokenStream> {
        let ecs_crate = &self.ecs;
        let job_crate = &self.job;
        let mut statements = Vec::new();
        for required in &args.requires {
            if has_generic_args(required) {
                statements.push(quote! {
                    if !app.is_plugin_added::<#required>() {
                        app.add_plugins(<#required as ::core::default::Default>::default());
                    }
                });
            } else {
                statements.push(quote! {
                    if !app.is_plugin_added::<#required>() {
                        app.add_plugins(#required);
                    }
                });
            }
        }
        for job in &args.jobs {
            statements.push(quote! {
                app.add_plugins(#job_crate::JobPlugin::<#job>::default());
            });
        }
        for message in &args.messages {
            statements.push(quote! {
                app.add_message::<#message>();
            });
        }
        for resource in &args.resources {
            statements.push(quote! {
                app.init_resource::<#resource>();
            });
        }
        for ty in &args.types {
            statements.push(quote! {
                app.register_type::<#ty>();
            });
        }
        for state in &args.ui_states {
            statements.push(quote! {
                app.add_plugins(#ecs_crate::UiStatePlugin::<#state>::default());
            });
        }
        for chunk in args.ui_events.chunks(8) {
            statements.push(quote! {
                app.add_plugins(#ecs_crate::UiIpcEventPlugin::<(#(#chunk,)*)>::default());
            });
        }
        match &args.configure {
            Some(ConfigureTarget::Method) => statements.push(quote!(Self::configure(self, app);)),
            Some(ConfigureTarget::Function(path)) => statements.push(quote!(#path(app);)),
            None => {}
        }
        statements
    }
}

enum ConfigureTarget {
    Method,
    Function(Path),
}

#[derive(Default)]
struct Arguments {
    requires: Vec<Type>,
    jobs: Vec<Type>,
    messages: Vec<Type>,
    resources: Vec<Type>,
    types: Vec<Type>,
    ui_states: Vec<Type>,
    ui_events: Vec<Type>,
    configure: Option<ConfigureTarget>,
    non_unique: bool,
    seen_requires: bool,
    seen_jobs: bool,
    seen_messages: bool,
    seen_resources: bool,
    seen_types: bool,
    seen_ui_states: bool,
    seen_ui_events: bool,
}

impl Arguments {
    fn is_empty(&self) -> bool {
        self.requires.is_empty()
            && self.jobs.is_empty()
            && self.messages.is_empty()
            && self.resources.is_empty()
            && self.types.is_empty()
            && self.ui_states.is_empty()
            && self.ui_events.is_empty()
            && self.configure.is_none()
    }

    fn parse_list(
        input: ParseStream,
        name: &Ident,
        seen: &mut bool,
        target: &mut Vec<Type>,
    ) -> syn::Result<()> {
        if *seen {
            return Err(syn::Error::new_spanned(name, format!("duplicate `{name}`")));
        }
        *seen = true;
        let content;
        parenthesized!(content in input);
        let items = Punctuated::<Type, Token![,]>::parse_terminated(&content)?;
        if items.is_empty() {
            return Err(syn::Error::new_spanned(
                name,
                format!("`{name}(...)` cannot be empty"),
            ));
        }
        target.extend(items);
        Ok(())
    }

    fn parse_clause(&mut self, input: ParseStream) -> syn::Result<()> {
        let name: Ident = input.parse()?;
        match name.to_string().as_str() {
            "requires" => {
                Self::parse_list(input, &name, &mut self.seen_requires, &mut self.requires)
            }
            "jobs" => Self::parse_list(input, &name, &mut self.seen_jobs, &mut self.jobs),
            "messages" => {
                Self::parse_list(input, &name, &mut self.seen_messages, &mut self.messages)
            }
            "resources" => {
                Self::parse_list(input, &name, &mut self.seen_resources, &mut self.resources)
            }
            "types" => Self::parse_list(input, &name, &mut self.seen_types, &mut self.types),
            "ui_states" => {
                Self::parse_list(input, &name, &mut self.seen_ui_states, &mut self.ui_states)
            }
            "ui_events" => {
                Self::parse_list(input, &name, &mut self.seen_ui_events, &mut self.ui_events)
            }
            "configure" => {
                if self.configure.is_some() {
                    return Err(syn::Error::new_spanned(name, "duplicate `configure`"));
                }
                if input.peek(Token![=]) {
                    input.parse::<Token![=]>()?;
                    self.configure = Some(ConfigureTarget::Function(input.parse()?));
                } else {
                    self.configure = Some(ConfigureTarget::Method);
                }
                Ok(())
            }
            "non_unique" => {
                if self.non_unique {
                    return Err(syn::Error::new_spanned(name, "duplicate `non_unique`"));
                }
                self.non_unique = true;
                Ok(())
            }
            _ => Err(syn::Error::new_spanned(
                name,
                "expected `requires`, `jobs`, `messages`, `resources`, `types`, `ui_states`, `ui_events`, `configure`, or `non_unique`",
            )),
        }
    }
}

impl Parse for Arguments {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            args.parse_clause(input)?;
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            } else if !input.is_empty() {
                return Err(input.error("expected `,`"));
            }
        }
        Ok(args)
    }
}

fn has_generic_args(ty: &Type) -> bool {
    let Type::Path(path) = ty else {
        return false;
    };
    path.path
        .segments
        .last()
        .is_some_and(|segment| matches!(segment.arguments, PathArguments::AngleBracketed(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn plugin_expands_all_declarative_clauses_and_configure() {
        let item: DeriveInput = parse_quote! {
            pub struct SamplePlugin;
        };
        let args = quote! {
            requires(OperationPlugin, TogglePlugin<Pin>),
            jobs(ReadFile, WriteFile),
            messages(LoadRequest, LoadCompleted),
            resources(StoreClock),
            types(Order, Active),
            ui_states(SampleUiState),
            ui_events(SampleUiEvent),
            configure,
            non_unique,
        };
        let output = Declaration::parse(args, item, PluginPaths::direct())
            .unwrap()
            .expand()
            .to_string();
        assert!(
            output
                .contains("if ! app . is_plugin_added :: < OperationPlugin > () { app . add_plugins (OperationPlugin) ; }")
        );
        assert!(output.contains(
            "if ! app . is_plugin_added :: < TogglePlugin < Pin > > () { app . add_plugins (< TogglePlugin < Pin > as :: core :: default :: Default > :: default ()) ; }"
        ));
        assert!(output.contains(
            "app . add_plugins (:: vmux_job :: JobPlugin :: < ReadFile > :: default ()) ;"
        ));
        assert!(output.contains("app . add_message :: < LoadRequest > () ;"));
        assert!(output.contains("app . init_resource :: < StoreClock > () ;"));
        assert!(output.contains("app . register_type :: < Order > () ;"));
        assert!(output.contains(
            "app . add_plugins (:: vmux_ecs :: UiStatePlugin :: < SampleUiState > :: default ()) ;"
        ));
        assert!(output.contains(
            "app . add_plugins (:: vmux_ecs :: UiIpcEventPlugin :: < (SampleUiEvent ,) > :: default ()) ;"
        ));
        assert!(output.contains("Self :: configure (self , app) ;"));
        assert!(output.contains("fn is_unique (& self) -> bool { false }"));
    }

    #[test]
    fn plugin_supports_named_configure_function() {
        let item: DeriveInput = parse_quote! {
            pub struct CustomPlugin;
        };
        let output = Declaration::parse(
            quote!(requires(TimePlugin), configure = setup),
            item,
            PluginPaths::direct(),
        )
        .unwrap()
        .expand()
        .to_string();
        assert!(output.contains("setup (app) ;"));
    }

    #[test]
    fn plugin_rejects_invalid_inputs() {
        let cases: Vec<(TokenStream, DeriveInput)> = vec![
            (
                quote!(),
                parse_quote!(
                    pub struct EmptyPlugin;
                ),
            ),
            (
                quote!(non_unique),
                parse_quote!(
                    pub struct OnlyFlagPlugin;
                ),
            ),
            (
                quote!(requires()),
                parse_quote!(
                    pub struct EmptyClausePlugin;
                ),
            ),
            (
                quote!(unknown(Foo)),
                parse_quote!(
                    pub struct BadClausePlugin;
                ),
            ),
            (
                quote!(requires(A), requires(B)),
                parse_quote!(
                    pub struct DupClausePlugin;
                ),
            ),
            (
                quote!(requires(A)),
                parse_quote!(
                    pub enum NotAStruct {
                        A,
                    }
                ),
            ),
        ];
        for (args, item) in cases {
            assert!(Declaration::parse(args, item, PluginPaths::direct()).is_err());
        }
    }
}
