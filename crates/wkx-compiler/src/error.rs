use thiserror::Error;

/// Errors produced while evaluating `<Dynamic>` trees or compiling memory images.
#[derive(Debug, Error)]
pub enum CompilerError {
    #[error("XML parsing error: {0}")]
    Xml(#[from] quick_xml::Error),

    #[error("XML attribute error: {0}")]
    XmlAttr(#[from] quick_xml::events::attributes::AttrError),

    #[error("base64 decode error: {0}")]
    Base64(#[from] base64::DecodeError),

    #[error("dynamic evaluation error: {0}")]
    Evaluation(String),

    #[error("memory image compilation error: {0}")]
    ImageBuild(String),

    #[error("invalid value for parameter '{param}': {detail}")]
    InvalidValue { param: String, detail: String },
}
