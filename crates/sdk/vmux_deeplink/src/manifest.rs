use std::fmt::{self, Display, Formatter, Write};

use crate::model::{FileAssociation, SchemeRole, UrlScheme};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacosPlistEntry {
    pub xml: String,
    pub url_schemes: Vec<String>,
    pub document_extensions: Vec<String>,
}

impl MacosPlistEntry {
    pub fn render_fragments(schemes: &[UrlScheme], associations: &[FileAssociation]) -> Self {
        let mut url_schemes = Vec::new();
        for entry in schemes {
            let normalized = entry.scheme.to_ascii_lowercase();
            if !url_schemes.contains(&normalized) {
                url_schemes.push(normalized);
            }
        }
        let mut document_extensions = Vec::new();
        for assoc in associations {
            for ext in &assoc.extensions {
                let normalized = ext.trim().trim_start_matches('.').to_ascii_lowercase();
                if !normalized.is_empty() && !document_extensions.contains(&normalized) {
                    document_extensions.push(normalized);
                }
            }
        }
        let mut xml = String::new();
        xml.push_str(&String::from(UrlTypesPlist(schemes)));
        xml.push_str(&String::from(DocumentTypesPlist(associations)));
        Self {
            xml,
            url_schemes,
            document_extensions,
        }
    }
}

impl From<(&[UrlScheme], &[FileAssociation])> for MacosPlistEntry {
    fn from((schemes, associations): (&[UrlScheme], &[FileAssociation])) -> Self {
        Self::render_fragments(schemes, associations)
    }
}

impl AsRef<str> for MacosPlistEntry {
    fn as_ref(&self) -> &str {
        &self.xml
    }
}

impl Display for MacosPlistEntry {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.xml)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinuxDesktopMimeTypes {
    pub line: String,
    pub mime_types: Vec<String>,
}

impl LinuxDesktopMimeTypes {
    pub fn render(schemes: &[UrlScheme], associations: &[FileAssociation]) -> Self {
        let mut mime_types = Vec::new();
        for entry in schemes {
            let handler = format!("x-scheme-handler/{}", entry.scheme.to_ascii_lowercase());
            if !mime_types.contains(&handler) {
                mime_types.push(handler);
            }
        }
        for assoc in associations {
            for mime in &assoc.mime_types {
                let normalized = mime.trim().to_ascii_lowercase();
                if !normalized.is_empty() && !mime_types.contains(&normalized) {
                    mime_types.push(normalized);
                }
            }
        }
        let mut line = String::from("MimeType=");
        for mime in &mime_types {
            line.push_str(mime);
            line.push(';');
        }
        Self { line, mime_types }
    }
}

impl From<(&[UrlScheme], &[FileAssociation])> for LinuxDesktopMimeTypes {
    fn from((schemes, associations): (&[UrlScheme], &[FileAssociation])) -> Self {
        Self::render(schemes, associations)
    }
}

impl AsRef<str> for LinuxDesktopMimeTypes {
    fn as_ref(&self) -> &str {
        &self.line
    }
}

impl Display for LinuxDesktopMimeTypes {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.line)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsRegistryEntry {
    pub key_path: String,
    pub value_name: String,
    pub value_data: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowsRegistryManifest {
    pub entries: Vec<WindowsRegistryEntry>,
}

impl WindowsRegistryManifest {
    pub fn render(
        app_id: &str,
        exe_path: &str,
        schemes: &[UrlScheme],
        associations: &[FileAssociation],
    ) -> Self {
        let command = format!("\"{exe_path}\" \"%1\"");
        let mut entries = Vec::new();
        for entry in schemes {
            let scheme = entry.scheme.to_ascii_lowercase();
            let base_key = format!(r"HKCU\Software\Classes\{scheme}");
            entries.push(WindowsRegistryEntry {
                key_path: base_key.clone(),
                value_name: String::new(),
                value_data: format!("URL:{scheme} Protocol"),
            });
            entries.push(WindowsRegistryEntry {
                key_path: base_key.clone(),
                value_name: "URL Protocol".to_string(),
                value_data: String::new(),
            });
            entries.push(WindowsRegistryEntry {
                key_path: format!(r"{base_key}\shell\open\command"),
                value_name: String::new(),
                value_data: command.clone(),
            });
        }
        for assoc in associations {
            let description = if assoc.description.trim().is_empty() {
                app_id
            } else {
                assoc.description.as_str()
            };
            for ext in &assoc.extensions {
                let normalized = ext.trim().trim_start_matches('.').to_ascii_lowercase();
                if normalized.is_empty() {
                    continue;
                }
                let prog_id = format!("{app_id}.{normalized}");
                entries.push(WindowsRegistryEntry {
                    key_path: format!(r"HKCU\Software\Classes\.{normalized}"),
                    value_name: String::new(),
                    value_data: prog_id.clone(),
                });
                entries.push(WindowsRegistryEntry {
                    key_path: format!(r"HKCU\Software\Classes\{prog_id}"),
                    value_name: String::new(),
                    value_data: description.to_string(),
                });
                entries.push(WindowsRegistryEntry {
                    key_path: format!(r"HKCU\Software\Classes\{prog_id}\shell\open\command"),
                    value_name: String::new(),
                    value_data: command.clone(),
                });
            }
        }
        Self { entries }
    }
}

impl From<(&str, &str, &[UrlScheme], &[FileAssociation])> for WindowsRegistryManifest {
    fn from(
        (app_id, exe_path, schemes, associations): (&str, &str, &[UrlScheme], &[FileAssociation]),
    ) -> Self {
        Self::render(app_id, exe_path, schemes, associations)
    }
}

#[derive(Clone, Copy)]
struct UrlTypesPlist<'a>(&'a [UrlScheme]);

impl From<UrlTypesPlist<'_>> for String {
    fn from(value: UrlTypesPlist<'_>) -> Self {
        if value.0.is_empty() {
            return Self::new();
        }
        let mut xml = Self::new();
        let _ = writeln!(xml, "<key>CFBundleURLTypes</key>");
        let _ = writeln!(xml, "<array>");
        for entry in value.0 {
            let normalized = entry.scheme.to_ascii_lowercase();
            let role = match entry.role {
                SchemeRole::Editor => "Editor",
                SchemeRole::Viewer => "Viewer",
                SchemeRole::Shell => "Shell",
                SchemeRole::None => "None",
            };
            let _ = writeln!(xml, "\t<dict>");
            let _ = writeln!(xml, "\t\t<key>CFBundleTypeRole</key>");
            let _ = writeln!(xml, "\t\t<string>{role}</string>");
            let _ = writeln!(xml, "\t\t<key>CFBundleURLName</key>");
            let _ = writeln!(
                xml,
                "\t\t<string>{}</string>",
                Self::from(XmlEscaped(&normalized))
            );
            let _ = writeln!(xml, "\t\t<key>CFBundleURLSchemes</key>");
            let _ = writeln!(xml, "\t\t<array>");
            let _ = writeln!(
                xml,
                "\t\t\t<string>{}</string>",
                Self::from(XmlEscaped(&normalized))
            );
            let _ = writeln!(xml, "\t\t</array>");
            let _ = writeln!(xml, "\t</dict>");
        }
        let _ = writeln!(xml, "</array>");
        xml
    }
}

#[derive(Clone, Copy)]
struct DocumentTypesPlist<'a>(&'a [FileAssociation]);

impl From<DocumentTypesPlist<'_>> for String {
    fn from(value: DocumentTypesPlist<'_>) -> Self {
        if value.0.is_empty() {
            return Self::new();
        }
        let mut xml = Self::new();
        let _ = writeln!(xml, "<key>CFBundleDocumentTypes</key>");
        let _ = writeln!(xml, "<array>");
        for assoc in value.0 {
            let type_name = if assoc.description.trim().is_empty() {
                assoc.extensions.first().map_or("Document", String::as_str)
            } else {
                assoc.description.as_str()
            };
            let _ = writeln!(xml, "\t<dict>");
            let _ = writeln!(xml, "\t\t<key>CFBundleTypeName</key>");
            let _ = writeln!(
                xml,
                "\t\t<string>{}</string>",
                Self::from(XmlEscaped(type_name))
            );
            let _ = writeln!(xml, "\t\t<key>CFBundleTypeRole</key>");
            let _ = writeln!(xml, "\t\t<string>Editor</string>");
            let _ = writeln!(xml, "\t\t<key>CFBundleTypeExtensions</key>");
            let _ = writeln!(xml, "\t\t<array>");
            for ext in &assoc.extensions {
                let normalized = ext.trim().trim_start_matches('.').to_ascii_lowercase();
                if !normalized.is_empty() {
                    let _ = writeln!(
                        xml,
                        "\t\t\t<string>{}</string>",
                        Self::from(XmlEscaped(&normalized))
                    );
                }
            }
            let _ = writeln!(xml, "\t\t</array>");
            if let Some(uti) = &assoc.uti {
                let _ = writeln!(xml, "\t\t<key>LSItemContentTypes</key>");
                let _ = writeln!(xml, "\t\t<array>");
                let _ = writeln!(
                    xml,
                    "\t\t\t<string>{}</string>",
                    Self::from(XmlEscaped(uti))
                );
                let _ = writeln!(xml, "\t\t</array>");
            }
            if !assoc.mime_types.is_empty() {
                let _ = writeln!(xml, "\t\t<key>CFBundleTypeMIMETypes</key>");
                let _ = writeln!(xml, "\t\t<array>");
                for mime in &assoc.mime_types {
                    let _ = writeln!(
                        xml,
                        "\t\t\t<string>{}</string>",
                        Self::from(XmlEscaped(mime))
                    );
                }
                let _ = writeln!(xml, "\t\t</array>");
            }
            let _ = writeln!(xml, "\t</dict>");
        }
        let _ = writeln!(xml, "</array>");
        xml
    }
}

#[derive(Clone, Copy)]
struct XmlEscaped<'a>(&'a str);

impl From<XmlEscaped<'_>> for String {
    fn from(value: XmlEscaped<'_>) -> Self {
        let mut out = String::with_capacity(value.0.len());
        for ch in value.0.chars() {
            match ch {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&apos;"),
                other => out.push(other),
            }
        }
        out
    }
}
