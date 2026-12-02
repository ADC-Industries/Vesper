//! What can go wrong talking to a Vesper server, mapped from its answer.

use std::fmt;

/// A request that didn't get what it asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientError {
    /// The server can't be reached (no answer, the connection dropped, a bad address).
    Unreachable(String),
    /// It answered with an error status (its `ErrorResponse`, or the body as text).
    Api {
        /// The status code.
        status: u16,
        /// The error's code (`ErrorResponse.error.code`), when it gave one.
        code: Option<String>,
        /// Its message, for people.
        message: String,
    },
    /// It answered `2xx` with something that isn't what was asked for.
    Unexpected(String),
}

impl ClientError {
    /// The error answer `status` with `body`: the server's `ErrorResponse`
    /// (`{"error": {"code", "message"}}`), an older `{"error": "…"}`, or the body as text.
    pub fn from_answer(status: u16, body: &[u8]) -> Self {
        let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let (code, message) = match &v["error"] {
            serde_json::Value::Object(o) => (
                o.get("code").and_then(|c| c.as_str()).map(str::to_string),
                o.get("message")
                    .and_then(|m| m.as_str())
                    .map(str::to_string),
            ),
            serde_json::Value::String(m) => (None, Some(m.clone())),
            _ => (None, None),
        };
        ClientError::Api {
            status,
            code,
            message: message.unwrap_or_else(|| String::from_utf8_lossy(body).trim().to_string()),
        }
    }

    /// The status code of an error answer.
    pub fn status(&self) -> Option<u16> {
        match self {
            ClientError::Api { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// The server's message (an error answer), or what went wrong.
    pub fn message(&self) -> &str {
        match self {
            ClientError::Unreachable(m) | ClientError::Unexpected(m) => m,
            ClientError::Api { message, .. } => message,
        }
    }

    /// The server didn't take the key (`401`): it was revoked, or the client never paired.
    pub fn is_unauthorized(&self) -> bool {
        self.status() == Some(401)
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::Unreachable(m) => write!(f, "the server can't be reached: {m}"),
            ClientError::Api {
                status, message, ..
            } => write!(f, "the server answered {status}: {message}"),
            ClientError::Unexpected(m) => {
                write!(f, "the server answered something unexpected: {m}")
            }
        }
    }
}

impl std::error::Error for ClientError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_answers_are_mapped() {
        let e = ClientError::from_answer(
            409,
            br#"{"error":{"code":"conflict","message":"set up already"}}"#,
        );
        assert_eq!(
            e,
            ClientError::Api {
                status: 409,
                code: Some("conflict".into()),
                message: "set up already".into()
            }
        );
        assert_eq!(e.to_string(), "the server answered 409: set up already");
        assert_eq!(e.status(), Some(409));
        assert!(!e.is_unauthorized());
        // An older answer, and one that isn't JSON.
        let e = ClientError::from_answer(401, br#"{"error":"not paired"}"#);
        assert_eq!(e.message(), "not paired");
        assert!(e.is_unauthorized());
        let e = ClientError::from_answer(502, b" Bad Gateway \n");
        assert_eq!(e.message(), "Bad Gateway");
        assert_eq!(ClientError::Unreachable("x".into()).status(), None);
    }
}
