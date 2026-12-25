//! Stateless document operations. Drafts never enter the instance registry.
use crate::{MAX_BYTES, config, import_openapi};
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct Document {
    // Send JSON text so the browser can retain exact numeric tokens.
    pub document: String,
    warnings: Vec<String>,
}

pub(crate) fn template(name: &str) -> Option<&'static str> {
    Some(match name {
        "static" => include_str!("../examples/reporting.yaml"),
        "stateful" => include_str!("../examples/reporting-stateful.yaml"),
        "async" => include_str!("../examples/async.yaml"),
        "references" => include_str!("../examples/reporting-references.yaml"),
        "rules" => include_str!("../examples/reporting-rules.yaml"),
        "messaging" => include_str!("../examples/reporting-messaging.yaml"),
        "reporting" => include_str!("../examples/reporting-workflow.yaml"),
        "outage" => include_str!("../examples/outage.yaml"),
        "resilience" => include_str!("../examples/resilience.yaml"),
        "authentication" => include_str!("../examples/authentication.yaml"),
        "webhook" => include_str!("../examples/webhook.yaml"),
        _ => return None,
    })
}

pub(crate) fn prepare(
    text: &str,
    openapi: bool,
    transforms: &crate::TransformPolicy,
) -> Result<Document, String> {
    let imported;
    let source = if openapi {
        imported = import_openapi(text)?;
        &imported
    } else {
        text
    };
    let value = config::parse(source)?;
    let document = serde_json::to_string(&value).map_err(|e| e.to_string())?;
    if document.len() > MAX_BYTES {
        return Err("export exceeds 1 MiB".into());
    }
    // Validate the actual download. Refuse even a syntactically valid conversion
    // if the production reader sees different values after normalization.
    if config::parse(&document)? != value {
        return Err("JSON export would change scenario values".into());
    }
    let scenario = config::load_approved(&document, None, false, transforms)?;
    Ok(Document {
        document,
        warnings: scenario.warnings,
    })
}
