use std::fmt;

/// Errors returned by the joint-control layer. No variant silently accepts an
/// invalid command.
#[derive(Debug, Clone, PartialEq)]
pub enum ControlError {
    Ffi(String),
    ModelLoad(String),
    UnknownJoint(String),
    NotFinite { joint: String, value: f64 },
    OutOfRange { joint: String, value: f64, lower: f64, upper: f64 },
    InvalidState { state: String, event: String },
    EmergencyStopped,
    InvalidArgument(String),
    Instability(String),
    Io(String),
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ControlError::Ffi(msg) => write!(f, "MuJoCo FFI error: {msg}"),
            ControlError::ModelLoad(msg) => write!(f, "Model load error: {msg}"),
            ControlError::UnknownJoint(name) => write!(f, "Unknown joint: {name}"),
            ControlError::NotFinite { joint, value } => {
                write!(f, "Non-finite target {value} for joint {joint}")
            }
            ControlError::OutOfRange { joint, value, lower, upper } => {
                write!(f, "Target {value} for joint {joint} is outside [{lower}, {upper}]")
            }
            ControlError::InvalidState { state, event } => {
                write!(f, "Invalid state transition: {event} in state {state}")
            }
            ControlError::EmergencyStopped => write!(f, "Emergency stop is latched; reset first"),
            ControlError::InvalidArgument(msg) => write!(f, "Invalid argument: {msg}"),
            ControlError::Instability(msg) => write!(f, "Instability detected: {msg}"),
            ControlError::Io(msg) => write!(f, "I/O error: {msg}"),
        }
    }
}

impl std::error::Error for ControlError {}
