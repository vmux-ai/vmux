use vmux_contract::event::{DiagSeverity, FileDiagnostic};

pub(super) struct DiagnosticPresentation(pub(super) DiagSeverity);

impl TryFrom<(&[FileDiagnostic], u32)> for DiagnosticPresentation {
    type Error = ();

    fn try_from((diags, line): (&[FileDiagnostic], u32)) -> Result<Self, Self::Error> {
        diags
            .iter()
            .filter(|diagnostic| diagnostic.line == line)
            .map(|diagnostic| diagnostic.severity)
            .min_by_key(|severity| match severity {
                DiagSeverity::Error => 0,
                DiagSeverity::Warning => 1,
                DiagSeverity::Info => 2,
                DiagSeverity::Hint => 3,
            })
            .map(Self)
            .ok_or(())
    }
}

impl From<DiagnosticPresentation> for &'static str {
    fn from(presentation: DiagnosticPresentation) -> Self {
        match presentation.0 {
            DiagSeverity::Error => "text-destructive",
            DiagSeverity::Warning => "text-warning",
            DiagSeverity::Info => "text-info",
            DiagSeverity::Hint => "text-muted-foreground",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_selects_the_strongest_diagnostic() {
        let diagnostic = |line, severity| FileDiagnostic {
            line,
            start_col: 0,
            end_col: 1,
            severity,
            message: String::new(),
            source: None,
        };
        let diagnostics = vec![
            diagnostic(3, DiagSeverity::Warning),
            diagnostic(3, DiagSeverity::Error),
        ];
        assert_eq!(
            DiagnosticPresentation::try_from((diagnostics.as_slice(), 3))
                .ok()
                .map(|presentation| presentation.0),
            Some(DiagSeverity::Error)
        );
        assert!(DiagnosticPresentation::try_from((diagnostics.as_slice(), 4)).is_err());
    }
}
