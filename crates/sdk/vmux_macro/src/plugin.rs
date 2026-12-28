use proc_macro2::TokenStream;
use quote::quote;
use syn::parenthesized;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Data, DeriveInput, Ident, Path, PathArguments, Token, Type};

pub(crate) struct PluginPaths {
    pub(crate) app: Path,
    pub(crate) ecs: Path,
}

impl Default for PluginPaths {
    fn default() -> Self {
        Self {
            app: syn::parse_quote!(::bevy_app),
            ecs: syn::parse_quote!(::vmux_ecs),
        }
    }
}

pub(crate) struct Declaration {
    item: DeriveInput,
    args: Arguments,
    paths: PluginPaths,
}

impl TryFrom<(TokenStream, DeriveInput, PluginPaths)> for Declaration {
    type Error = syn::Error;

    fn try_from((args, item, paths): (TokenStream, DeriveInput, PluginPaths)) -> syn::Result<Self> {
        if !matches!(item.data, Data::Struct(_)) {
            return Err(syn::Error::new_spanned(
                &item,
                "#[plugin] applies to a struct",
            ));
        }
        let args = syn::parse2::<Arguments>(args)?;
        let empty = args.requires.is_empty()
            && args.messages.is_empty()
            && args.resources.is_empty()
            && args.types.is_empty()
            && args.ui_states.is_empty()
            && args.ui_events.is_empty()
            && args.configure.is_none();
        if empty {
            return Err(syn::Error::new_spanned(
                &item,
                "#[plugin] requires at least one clause or `configure`",
            ));
        }
        Ok(Self { item, args, paths })
    }
}

impl From<Declaration> for TokenStream {
    fn from(declaration: Declaration) -> Self {
        let item = &declaration.item;
        let name = &item.ident;
        let app_crate = &declaration.paths.app;
        let ecs_crate = &declaration.paths.ecs;
        let args = &declaration.args;
        let (impl_generics, ty_generics, where_clause) = item.generics.split_for_impl();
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
        let unique = if args.non_unique {
            quote!(
                fn is_unique(&self) -> bool {
                    false
                }
            )
        } else {
            TokenStream::new()
        };
        quote! {
            #item
            impl #impl_generics #app_crate::Plugin for #name #ty_generics #where_clause {
                fn build(&self, app: &mut #app_crate::App) { #(#statements)* }
                #unique
            }
        }
    }
}

enum ConfigureTarget {
    Method,
    Function(Path),
}

#[derive(Default)]
struct Arguments {
    requires: Vec<Type>,
    messages: Vec<Type>,
    resources: Vec<Type>,
    types: Vec<Type>,
    ui_states: Vec<Type>,
    ui_events: Vec<Type>,
    configure: Option<ConfigureTarget>,
    non_unique: bool,
    seen_requires: bool,
    seen_messages: bool,
    seen_resources: bool,
    seen_types: bool,
    seen_ui_states: bool,
    seen_ui_events: bool,
}

impl Parse for Arguments {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            let name: Ident = input.parse()?;
            let list_target = match name.to_string().as_str() {
                "requires" => Some((&mut args.seen_requires, &mut args.requires)),
                "messages" => Some((&mut args.seen_messages, &mut args.messages)),
                "resources" => Some((&mut args.seen_resources, &mut args.resources)),
                "types" => Some((&mut args.seen_types, &mut args.types)),
                "ui_states" => Some((&mut args.seen_ui_states, &mut args.ui_states)),
                "ui_events" => Some((&mut args.seen_ui_events, &mut args.ui_events)),
                "configure" => {
                    if args.configure.is_some() {
                        return Err(syn::Error::new_spanned(name, "duplicate `configure`"));
                    }
                    if input.peek(Token![=]) {
                        input.parse::<Token![=]>()?;
                        args.configure = Some(ConfigureTarget::Function(input.parse()?));
                    } else {
                        args.configure = Some(ConfigureTarget::Method);
                    }
                    None
                }
                "non_unique" => {
                    if args.non_unique {
                        return Err(syn::Error::new_spanned(name, "duplicate `non_unique`"));
                    }
                    args.non_unique = true;
                    None
                }
                _ => {
                    return Err(syn::Error::new_spanned(
                        name,
                        "expected `requires`, `messages`, `resources`, `types`, `ui_states`, `ui_events`, `configure`, or `non_unique`",
                    ));
                }
            };
            if let Some((seen, target)) = list_target {
                if *seen {
                    return Err(syn::Error::new_spanned(
                        &name,
                        format!("duplicate `{name}`"),
                    ));
                }
                *seen = true;
                let content;
                parenthesized!(content in input);
                let items = Punctuated::<Type, Token![,]>::parse_terminated(&content)?;
                if items.is_empty() {
                    return Err(syn::Error::new_spanned(
                        &name,
                        format!("`{name}(...)` cannot be empty"),
                    ));
                }
                target.extend(items);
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
            messages(LoadRequest, LoadCompleted),
            resources(StoreClock),
            types(Order, Active),
            ui_states(SampleUiState),
            ui_events(SampleUiEvent),
            configure,
            non_unique,
        };
        let declaration = Declaration::try_from((args, item, PluginPaths::default())).unwrap();
        let output = TokenStream::from(declaration).to_string();
        assert!(
            output
                .contains("if ! app . is_plugin_added :: < OperationPlugin > () { app . add_plugins (OperationPlugin) ; }")
        );
        assert!(output.contains(
            "if ! app . is_plugin_added :: < TogglePlugin < Pin > > () { app . add_plugins (< TogglePlugin < Pin > as :: core :: default :: Default > :: default ()) ; }"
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
        let declaration = Declaration::try_from((
            quote!(requires(TimePlugin), configure = setup),
            item,
            PluginPaths::default(),
        ))
        .unwrap();
        let output = TokenStream::from(declaration).to_string();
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
            assert!(Declaration::try_from((args, item, PluginPaths::default())).is_err());
        }
    }
}
