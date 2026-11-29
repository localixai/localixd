//! The errors the fake agent answers with, as the TypeScript ACP SDK's `RequestError` writes them.

use serde_json::{Map, Value, json};

/// A JSON-RPC error as the SDK's `RequestError` writes it; a plain failure is `-32603` with its
/// words and no data, as the SDK's `errorOf` reports one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcError {
    /// The code.
    pub code: i64,
    /// The words.
    pub message: String,
    /// What else it carries; `None` is left out of the message.
    pub data: Option<Value>,
}

impl RpcError {
    pub(super) fn new(code: i64, message: impl Into<String>, data: Option<Value>) -> Self {
        Self {
            code,
            message: message.into(),
            data,
        }
    }

    /// `-32602`.
    #[must_use]
    pub fn invalid_params(data: Value) -> Self {
        Self::new(-32602, "Invalid params", Some(data))
    }

    /// `-32602` with words after the SDK's.
    #[must_use]
    pub fn invalid_params_because(data: Value, why: &str) -> Self {
        Self::new(-32602, format!("Invalid params: {why}"), Some(data))
    }

    /// `-32603` with data.
    #[must_use]
    pub fn internal(data: Value) -> Self {
        Self::new(-32603, "Internal error", Some(data))
    }

    /// A failure that is not a protocol error, as the SDK reports a thrown `Error`.
    #[must_use]
    pub fn other(why: impl Into<String>) -> Self {
        Self::new(-32603, why, None)
    }

    /// `-32800`.
    #[must_use]
    pub fn cancelled() -> Self {
        Self::new(-32800, "Request cancelled", None)
    }

    /// `-32000`.
    #[must_use]
    pub fn auth_required() -> Self {
        Self::new(-32000, "Authentication required", None)
    }

    /// `-32002` naming the session.
    #[must_use]
    pub fn session_not_found(id: &Value) -> Self {
        Self::new(
            -32002,
            "Resource not found",
            Some(json!({ "sessionId": id })),
        )
    }

    /// `-32601` naming the method.
    #[must_use]
    pub fn method_not_found(method: &str) -> Self {
        let words = format!("\"Method not found\": {method}");
        Self::new(-32601, words, Some(json!({ "method": method })))
    }

    /// `-32600`.
    pub(super) fn invalid_request(data: Option<Value>, why: Option<&str>) -> Self {
        let words = why.map_or_else(
            || "Invalid request".to_owned(),
            |why| format!("Invalid request: {why}"),
        );
        Self::new(-32600, words, data)
    }

    /// The error a closed connection gives a message sent on it.
    pub(super) fn closed() -> Self {
        Self::other("ACP connection closed")
    }

    /// The error as a message's `error`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut error = Map::new();
        error.insert("code".into(), self.code.into());
        error.insert("message".into(), self.message.clone().into());
        if let Some(data) = &self.data {
            error.insert("data".into(), data.clone());
        }
        Value::Object(error)
    }
}
