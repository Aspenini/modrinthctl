use serde_json::Value;
use std::fmt;

/// An error response returned by Modrinth.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    /// Machine-readable error name, for example `invalid_input`.
    pub error: Option<String>,
    /// Human-readable description from the API.
    pub description: Option<String>,
    /// Additional context some responses include.
    pub details: Option<Value>,
    pub method: String,
    pub path: String,
    /// Token scope the documentation lists for this endpoint.
    pub required_scope: Option<&'static str>,
    /// Seconds until the rate limit resets (429 responses only).
    pub retry_after: Option<u64>,
    /// True if a write may have been applied although the server reported a failure.
    pub outcome_unknown: bool,
}

#[derive(Debug, Clone)]
pub enum Error {
    Api(Box<ApiError>),
    /// The request did not produce a complete response.
    Network {
        method: String,
        path: String,
        message: String,
        timeout: bool,
        /// True if a write was sent but its result is not known. Do not retry blindly.
        outcome_unknown: bool,
    },
    /// The server answered successfully, but not in the expected format.
    Decode {
        path: String,
        message: String,
    },
    /// The arguments cannot form a valid request. Nothing was sent.
    InvalidInput(String),
    /// The endpoint needs a token and none was configured. Nothing was sent.
    MissingToken {
        required_scope: Option<&'static str>,
    },
    /// Dry-run mode recorded this request; there is no response to return.
    DryRun,
    /// A local file could not be written.
    Io(String),
}

impl Error {
    pub fn status(&self) -> Option<u16> {
        match self {
            Error::Api(e) => Some(e.status),
            _ => None,
        }
    }

    /// Whether a write may have been applied despite this error.
    pub fn outcome_unknown(&self) -> bool {
        match self {
            Error::Api(e) => e.outcome_unknown,
            Error::Network {
                outcome_unknown, ..
            } => *outcome_unknown,
            _ => false,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(e) => {
                write!(f, "HTTP {} from {} {}", e.status, e.method, e.path)?;
                if let Some(name) = &e.error {
                    write!(f, ": {name}")?;
                }
                if let Some(description) = &e.description {
                    write!(f, ": {description}")?;
                }
                if let Some(details) = &e.details {
                    write!(f, " {details}")?;
                }
                match e.status {
                    404 if e.description.is_none() => {
                        f.write_str(": not found, or not visible with the current credentials")?;
                    }
                    410 => f.write_str(": Modrinth has retired this API version")?,
                    _ => {}
                }
                Ok(())
            }
            Error::Network {
                method,
                path,
                message,
                timeout,
                ..
            } => {
                let what = if *timeout {
                    "timed out"
                } else {
                    "network error"
                };
                write!(f, "{method} {path}: {what}: {message}")
            }
            Error::Decode { path, message } => {
                write!(f, "unexpected response from {path}: {message}")
            }
            Error::InvalidInput(message) => f.write_str(message),
            Error::MissingToken { required_scope } => {
                f.write_str("this operation requires a Modrinth token")?;
                if let Some(scope) = required_scope {
                    write!(f, " with the {scope} scope")?;
                }
                Ok(())
            }
            Error::DryRun => f.write_str("dry run: the request was not sent"),
            Error::Io(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}
