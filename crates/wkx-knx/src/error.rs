use thiserror::Error;

/// Errors returned by the KNX protocol stack and KNXnet/IP client.
#[derive(Debug, Error)]
pub enum KnxError {
    #[error("network I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid KNX frame: {0}")]
    InvalidFrame(&'static str),

    #[error("unexpected KNXnet/IP service: expected 0x{expected:04X}, got 0x{actual:04X}")]
    UnexpectedService { expected: u16, actual: u16 },

    #[error("KNXnet/IP {service} failed with status 0x{status:02X}")]
    GatewayStatus { service: &'static str, status: u8 },

    #[error("KNXnet/IP request timed out")]
    Timeout,

    #[error("invalid KNX address: {0}")]
    InvalidAddress(String),

    #[error("KNX connection disconnected")]
    Disconnected,

    #[error("KNX transport layer NAK received")]
    TransportNak,

    #[error("device mask version mismatch: expected {expected}, got {actual}")]
    MaskVersionMismatch { expected: String, actual: String },

    #[error("load state mismatch on object {object_index}: expected {expected}, got {actual}")]
    LoadStateError {
        object_index: u8,
        expected: u8,
        actual: u8,
    },

    #[error("read-back verification failed at address 0x{address:04X} offset {offset}")]
    VerificationFailed { address: u16, offset: usize },

    #[error(
        "property comparison failed on obj={object_index} pid={property_id}: expected {expected}, got {actual}"
    )]
    PropertyCompareFailed {
        object_index: u8,
        property_id: u8,
        expected: String,
        actual: String,
    },

    #[error(
        "multiple devices in programming mode ({0}); press only one device's programming button"
    )]
    MultipleProgrammingDevices(String),
}
