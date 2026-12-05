use proc_macro2::TokenStream;
use syn::{Data, DeriveInput, Fields, Ident, LitStr, Type};

mod codegen;
mod graph;

pub(super) struct PluginInstall {
    pub(super) option: Ident,
    pub(super) plugins: Vec<syn::Path>,
    pub(super) feature: LitStr,
}

pub(super) struct PluginOption {
    pub(super) field: Ident,
    pub(super) feature: LitStr,
    pub(super) presets: Vec<Ident>,
    pub(super) requires: Vec<Ident>,
}

impl PluginOption {
    fn matches(&self, feature: &LitStr, presets: &[Ident], requires: &[Ident]) -> bool {
        self.feature.value() == feature.value()
            && self.presets.len() == presets.len()
            && self
                .presets
                .iter()
                .all(|preset| presets.iter().any(|found| found == preset))
            && self.requires.len() == requires.len()
            && self
                .requires
                .iter()
                .all(|required| requires.iter().any(|found| found == required))
    }
}

pub(super) struct AppPlugin {
    pub(super) ident: Ident,
    pub(super) visibility: syn::Visibility,
    pub(super) docs: Vec<syn::Attribute>,
    pub(super) installs: Vec<PluginInstall>,
    pub(super) plugin_options: Vec<PluginOption>,
    pub(super) preset_names: Vec<Ident>,
}

pub(crate) fn expand(input: DeriveInput) -> syn::Result<TokenStream> {
    let parsed = parse_app_plugin(input)?;
    codegen::expand_app_plugin(parsed)
}

fn parse_app_plugin(input: DeriveInput) -> syn::Result<AppPlugin> {
    let ident = input.ident.clone();
    let visibility = input.vis.clone();
    let docs = input
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("doc"))
        .cloned()
        .collect();
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &ident,
            "#[app_plugin] applies to an enum",
        ));
    };
    let mut parsed = AppPlugin {
        ident,
        visibility,
        docs,
        installs: Vec::new(),
        plugin_options: Vec::new(),
        preset_names: Vec::new(),
    };
    for variant in &data.variants {
        parse_variant(&mut parsed, variant)?;
    }
    if parsed.installs.is_empty() {
        return Err(syn::Error::new_spanned(
            &parsed.ident,
            "app plugin enum cannot be empty",
        ));
    }
    for option in &parsed.plugin_options {
        dependency_closure(option, &parsed.plugin_options)?;
    }
    Ok(parsed)
}

fn parse_variant(parsed: &mut AppPlugin, variant: &syn::Variant) -> syn::Result<()> {
    let Fields::Unnamed(unnamed) = &variant.fields else {
        return Err(syn::Error::new_spanned(
            &variant.fields,
            "app plugin variants contain at least one plugin type",
        ));
    };
    if unnamed.unnamed.is_empty() {
        return Err(syn::Error::new_spanned(
            unnamed,
            "app plugin variants contain at least one plugin type",
        ));
    }
    let mut plugins = Vec::new();
    for field in &unnamed.unnamed {
        let Type::Path(plugin) = &field.ty else {
            return Err(syn::Error::new_spanned(
                &field.ty,
                "app plugin variants contain plugin paths",
            ));
        };
        plugins.push(plugin.path.clone());
    }
    let (feature, option, presets, requires) = parse_attributes(variant)?;
    if let Some(existing) = parsed
        .plugin_options
        .iter()
        .find(|entry| entry.field == option)
    {
        if !existing.matches(&feature, &presets, &requires) {
            return Err(syn::Error::new_spanned(
                variant,
                "shared option must use the same feature, presets, and dependencies",
            ));
        }
    } else {
        for preset in &presets {
            if !parsed
                .preset_names
                .iter()
                .any(|existing| existing == preset)
            {
                parsed.preset_names.push(preset.clone());
            }
        }
        parsed.plugin_options.push(PluginOption {
            field: option.clone(),
            feature: feature.clone(),
            presets,
            requires,
        });
    }
    parsed.installs.push(PluginInstall {
        option,
        plugins,
        feature,
    });
    Ok(())
}

fn parse_attributes(
    variant: &syn::Variant,
) -> syn::Result<(LitStr, Ident, Vec<Ident>, Vec<Ident>)> {
    let mut feature = None;
    let mut option = None;
    let mut presets = Vec::new();
    let mut requires = Vec::new();
    for attribute in &variant.attrs {
        if !attribute.path().is_ident("plugin") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("feature") {
                if feature.is_some() {
                    return Err(meta.error("duplicate feature"));
                }
                feature = Some(meta.value()?.parse::<LitStr>()?);
                return Ok(());
            }
            if meta.path.is_ident("option") {
                if option.is_some() {
                    return Err(meta.error("duplicate option"));
                }
                option = Some(meta.value()?.parse::<Ident>()?);
                return Ok(());
            }
            if meta.path.is_ident("requires") {
                meta.parse_nested_meta(|dependency| {
                    let Some(required) = dependency.path.get_ident() else {
                        return Err(dependency.error("dependency must be an identifier"));
                    };
                    requires.push(required.clone());
                    Ok(())
                })?;
                return Ok(());
            }
            let Some(preset) = meta.path.get_ident() else {
                return Err(meta.error("preset must be an identifier"));
            };
            presets.push(preset.clone());
            Ok(())
        })?;
    }
    let feature = feature
        .ok_or_else(|| syn::Error::new_spanned(variant, "missing #[plugin(feature = \"...\")]"))?;
    if feature.value().is_empty() {
        return Err(syn::Error::new(feature.span(), "feature cannot be empty"));
    }
    let option = option.unwrap_or_else(|| {
        Ident::new(
            &snake_case(&variant.ident.to_string()),
            variant.ident.span(),
        )
    });
    Ok((feature, option, presets, requires))
}

pub(super) fn dependency_closure<'a>(
    option: &'a PluginOption,
    options: &'a [PluginOption],
) -> syn::Result<Vec<&'a PluginOption>> {
    let mut path = vec![option.field.clone()];
    let mut found = Vec::new();
    collect_dependencies(option, options, &mut path, &mut found)?;
    Ok(found)
}

fn collect_dependencies<'a>(
    option: &'a PluginOption,
    options: &'a [PluginOption],
    path: &mut Vec<Ident>,
    found: &mut Vec<&'a PluginOption>,
) -> syn::Result<()> {
    for required in &option.requires {
        if path.iter().any(|field| field == required) {
            return Err(syn::Error::new_spanned(
                required,
                "plugin option dependency cycle",
            ));
        }
        let Some(dependency) = options.iter().find(|entry| entry.field == *required) else {
            return Err(syn::Error::new_spanned(
                required,
                "unknown plugin option dependency",
            ));
        };
        if found.iter().any(|entry| entry.field == dependency.field) {
            continue;
        }
        path.push(required.clone());
        collect_dependencies(dependency, options, path, found)?;
        path.pop();
        found.push(dependency);
    }
    Ok(())
}

pub(super) fn dependent_closure<'a>(
    option: &'a PluginOption,
    options: &'a [PluginOption],
) -> syn::Result<Vec<&'a PluginOption>> {
    let mut found = Vec::new();
    for candidate in options {
        if dependency_closure(candidate, options)?
            .iter()
            .any(|dependency| dependency.field == option.field)
        {
            found.push(candidate);
        }
    }
    Ok(found)
}

fn snake_case(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut value = String::new();
    for (index, character) in chars.iter().copied().enumerate() {
        let previous = index.checked_sub(1).and_then(|at| chars.get(at)).copied();
        let next = chars.get(index + 1).copied();
        if character.is_uppercase()
            && index > 0
            && (previous.is_some_and(|found| found.is_lowercase() || found.is_numeric())
                || next.is_some_and(char::is_lowercase))
        {
            value.push('_');
        }
        value.extend(character.to_lowercase());
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_names_become_builder_methods() {
        assert_eq!(snake_case("Core"), "core");
        assert_eq!(snake_case("MobilePages"), "mobile_pages");
        assert_eq!(snake_case("MCPServer"), "mcp_server");
    }
}
