use thiserror::Error;

/// Errors produced while parsing KNX master, `.knxprod`, or `.knxproj` archives.
#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("XML parsing error: {0}")]
    Xml(#[from] quick_xml::Error),

    #[error("XML attribute error: {0}")]
    XmlAttr(#[from] quick_xml::events::attributes::AttrError),

    #[error("unsupported or invalid KNX archive: {0}")]
    InvalidArchive(String),

    #[error("project archive is password-protected; a password is required")]
    PasswordRequired,

    #[error("invalid password for encrypted project archive")]
    InvalidPassword,
}
