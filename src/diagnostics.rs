//! Structured diagnostic events shared across Native and Web SDK hosts.
//!
//! Host applications can match on [`DiagnosticCode`] and [`DiagnosticDomain`]
//! programmatically rather than scraping log strings. Human-readable
//! [`DiagnosticEvent::message`] text is intended for debugging and inspectors.

use serde::{Deserialize, Serialize};

/// Severity of a structured renderer or loader diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

/// Subsystem that emitted a [`DiagnosticEvent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiagnosticDomain {
    Asset,
    Material,
    Skeleton,
    Animation,
    Avfx,
    Scene,
    Render,
    WebGpu,
}

/// Stable programmatic classification for diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCode {
    MissingResource,
    ResourceReadFailed,
    ParseFailed,
    MaterialFallback,
    MissingBone,
    AvfxUnsupportedFeature,
    AvfxToneMapNote,
    RenderFallback,
    DeviceLost,
    Other,
}

/// Machine-readable diagnostic event emitted during loading, scene evaluation,
/// or GPU rendering.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticEvent {
    pub severity: Severity,
    pub domain: DiagnosticDomain,
    pub code: DiagnosticCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub message: String,
}

impl DiagnosticEvent {
    pub fn new(
        severity: Severity,
        domain: DiagnosticDomain,
        code: DiagnosticCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            domain,
            code,
            entity: None,
            path: None,
            message: message.into(),
        }
    }

    pub fn warning(
        domain: DiagnosticDomain,
        code: DiagnosticCode,
        message: impl Into<String>,
    ) -> Self {
        Self::new(Severity::Warning, domain, code, message)
    }

    pub fn error(
        domain: DiagnosticDomain,
        code: DiagnosticCode,
        message: impl Into<String>,
    ) -> Self {
        Self::new(Severity::Error, domain, code, message)
    }

    pub fn info(
        domain: DiagnosticDomain,
        code: DiagnosticCode,
        message: impl Into<String>,
    ) -> Self {
        Self::new(Severity::Info, domain, code, message)
    }

    pub fn with_entity(mut self, entity: impl Into<String>) -> Self {
        self.entity = Some(entity.into());
        self
    }

    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Classify a parser-originated AVFX warning string into a structured event
    /// without altering internal `icexiv-avfx` parser semantics.
    pub fn from_avfx_warning(message: impl Into<String>, entity: Option<&str>) -> Self {
        let message = message.into();
        let (severity, code) = if message.contains("bATM=1") {
            (Severity::Info, DiagnosticCode::AvfxToneMapNote)
        } else if message.contains("missing") || message.contains("not found") {
            (Severity::Warning, DiagnosticCode::MissingResource)
        } else {
            (Severity::Warning, DiagnosticCode::AvfxUnsupportedFeature)
        };
        let mut event = Self::new(severity, DiagnosticDomain::Avfx, code, message);
        if let Some(entity) = entity {
            event.entity = Some(entity.to_owned());
        }
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_event_serializes_in_camel_case_and_omits_empty_fields() {
        let event = DiagnosticEvent::warning(
            DiagnosticDomain::Asset,
            DiagnosticCode::MissingResource,
            "missing texture",
        )
        .with_path("chara/weapon/w0001/texture/a.tex");
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(value["severity"], "warning");
        assert_eq!(value["domain"], "asset");
        assert_eq!(value["code"], "missing_resource");
        assert_eq!(value["path"], "chara/weapon/w0001/texture/a.tex");
        assert!(value.get("entity").is_none());
    }

    #[test]
    fn avfx_warning_adapter_classifies_known_patterns() {
        let tone = DiagnosticEvent::from_avfx_warning(
            "bATM=1 requests scene exposure",
            Some("weapon"),
        );
        assert_eq!(tone.code, DiagnosticCode::AvfxToneMapNote);
        assert_eq!(tone.severity, Severity::Info);
        assert_eq!(tone.entity.as_deref(), Some("weapon"));

        let generic = DiagnosticEvent::from_avfx_warning("Ptcl[0].Data unsupported", None);
        assert_eq!(generic.code, DiagnosticCode::AvfxUnsupportedFeature);
        assert_eq!(generic.severity, Severity::Warning);
    }
}
