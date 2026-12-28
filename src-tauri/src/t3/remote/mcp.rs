//! A minimal MCP client for T3 Code's `/mcp` endpoint. It reads, and it can
//! send the one message that starts a thread, behind the runner's permit.
//!
//! T3 Code serves MCP over Streamable HTTP with sessions (protocol
//! `2025-06-18`): `initialize` answers with an `Mcp-Session-Id` header,
//! every later message carries it (a call without one gets 400), the
//! `notifications/initialized` notification gets 202, and a `DELETE` with
//! the header ends the session. Every POST must send `Content-Type:
//! application/json` and accept both `application/json` and
//! `text/event-stream`; an answer comes as plain JSON or as server-sent
//! events, so both are read.
//!
//! [`ALLOWED_CALLS`] is everything this client may send by itself: all of
//! it reads. [`ACTING_CALLS`] is the one message that acts, starting a
//! thread, and it can be written only by [`acting_message`], which takes
//! the runner's [`ActPermit`]: the proof that "This computer carries out
//! decisions" is on. The two functions that write a JSON-RPC message
//! refuse anything not on their list, so a change elsewhere cannot make PR
//! Status act in the user's T3 Code, and nothing acts without the permit.
//! On a phone the permit has no value, so no acting message can be written
//! there at all.

use serde_json::{Map, Value, json};

use super::http::{HttpError, HttpRequest, HttpResponse, Method, RemoteHttp};
use crate::t3::cli::ActPermit;

/// The protocol version asked for. T3 Code 0.1.12 accepts it, with sessions.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Every JSON-RPC message PR Status may send to T3 Code without a permit:
/// the method, and for `tools/call` the tool. All three tools are read-only
/// in T3 Code.
pub const ALLOWED_CALLS: &[(&str, Option<&str>)] = &[
    ("initialize", None),
    ("notifications/initialized", None),
    ("tools/call", Some("t3_thread_list")),
    ("tools/call", Some("t3_environment_read")),
    ("tools/call", Some("t3_project_list")),
];

/// The tools that act in T3 Code. A call of one is written only by
/// [`acting_message`], with the runner's permit. A new one is a change to
/// the list in the project's notes of what PR Status may do in T3 Code.
pub const ACTING_CALLS: &[&str] = &["t3_thread_launch"];

/// Lists threads.
pub const TOOL_THREAD_LIST: &str = "t3_thread_list";
/// Reads the server's identity, including its label.
pub const TOOL_ENVIRONMENT_READ: &str = "t3_environment_read";
/// Lists projects.
pub const TOOL_PROJECT_LIST: &str = "t3_project_list";
/// Starts a thread. Acting: see [`ACTING_CALLS`].
pub const TOOL_THREAD_LAUNCH: &str = "t3_thread_launch";

/// Why an MCP exchange failed, by what the user should be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpError {
    /// 401 or 403: the token is not (or no longer) accepted.
    SignIn(String),
    /// No answer.
    Unreachable(String),
    /// Anything else. The text is for the log.
    Failed(String),
}

impl From<HttpError> for McpError {
    fn from(e: HttpError) -> Self {
        match e {
            HttpError::Unreachable(why) => McpError::Unreachable(why),
            HttpError::Other(why) => McpError::Failed(why),
        }
    }
}

/// Whether `method` (with `params`) is on [`ALLOWED_CALLS`].
pub fn is_allowed(method: &str, params: &Value) -> bool {
    let tool = params.get("name").and_then(Value::as_str);
    ALLOWED_CALLS.iter().any(|(m, t)| {
        *m == method
            && match t {
                None => true,
                Some(t) => tool == Some(*t),
            }
    })
}

/// Whether `params` is a call of a tool on [`ACTING_CALLS`].
pub fn is_acting(params: &Value) -> bool {
    params
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|tool| ACTING_CALLS.contains(&tool))
}

/// One JSON-RPC message that reads: a request when `id` is set, else a
/// notification. Anything not on [`ALLOWED_CALLS`] is refused, an acting
/// tool included.
pub fn message(id: Option<u64>, method: &str, params: Value) -> Result<String, McpError> {
    if !is_allowed(method, &params) {
        return Err(McpError::Failed(format!(
            "refused to send {method}: not on the allowed list"
        )));
    }
    Ok(write(id, method, params))
}

/// The one JSON-RPC request that acts: a `tools/call` of a tool on
/// [`ACTING_CALLS`]. It takes the runner's permit, so it can be written
/// only while "This computer carries out decisions" is on, and never on a
/// phone. Anything else is refused.
pub fn acting_message(_permit: &ActPermit, id: u64, params: Value) -> Result<String, McpError> {
    if !is_acting(&params) {
        return Err(McpError::Failed(
            "refused to send tools/call: not on the list of acting calls".into(),
        ));
    }
    Ok(write(Some(id), "tools/call", params))
}

fn write(id: Option<u64>, method: &str, params: Value) -> String {
    let mut msg = Map::new();
    msg.insert("jsonrpc".into(), json!("2.0"));
    if let Some(id) = id {
        msg.insert("id".into(), json!(id));
    }
    msg.insert("method".into(), json!(method));
    if !params.is_null() {
        msg.insert("params".into(), params);
    }
    Value::Object(msg).to_string()
}

/// The JSON-RPC messages in an answer: one JSON value (or a batch) for
/// `application/json`, the `data:` of each event for `text/event-stream`.
pub fn messages_of(content_type: Option<&str>, body: &str) -> Vec<Value> {
    let is_sse =
        content_type.is_some_and(|ct| ct.to_ascii_lowercase().starts_with("text/event-stream"));
    let values: Vec<Value> = if is_sse {
        sse_data(body)
            .iter()
            .filter_map(|data| serde_json::from_str(data).ok())
            .collect()
    } else {
        // A server that streams without saying so is read too.
        match serde_json::from_str::<Value>(body.trim()) {
            Ok(v) => vec![v],
            Err(_) => sse_data(body)
                .iter()
                .filter_map(|data| serde_json::from_str(data).ok())
                .collect(),
        }
    };
    values
        .into_iter()
        .flat_map(|v| match v {
            Value::Array(items) => items,
            other => vec![other],
        })
        .collect()
}

/// The data of each server-sent event, multi-line data joined by `\n`.
fn sse_data(body: &str) -> Vec<String> {
    let mut events = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in body.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            if !current.is_empty() {
                events.push(current.join("\n"));
                current.clear();
            }
        } else if let Some(data) = line.strip_prefix("data:") {
            current.push(data.strip_prefix(' ').unwrap_or(data));
        }
        // Comments (`: keepalive`), `event:`, `id:` and `retry:` are skipped.
    }
    if !current.is_empty() {
        events.push(current.join("\n"));
    }
    events
}

/// The `result` of the answer to request `id`.
pub fn result_of(content_type: Option<&str>, body: &str, id: u64) -> Result<Value, McpError> {
    let reply = messages_of(content_type, body)
        .into_iter()
        .find(|m| m.get("id").and_then(Value::as_u64) == Some(id) && m.get("method").is_none())
        .ok_or_else(|| McpError::Failed("no answer to the request in the response".into()))?;
    if let Some(error) = reply.get("error") {
        let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
        let text = error.get("message").and_then(Value::as_str).unwrap_or("");
        return Err(McpError::Failed(format!("error {code}: {text}")));
    }
    reply
        .get("result")
        .cloned()
        .ok_or_else(|| McpError::Failed("the answer has no result".into()))
}

/// What a `tools/call` result carries: its `structuredContent`, else its
/// first text content read as JSON. A tool error is a failure, with its
/// `code` (e.g. `capability_denied`) for the log.
pub fn tool_payload(result: &Value) -> Result<Value, McpError> {
    let text = result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|c| c.get("type").and_then(Value::as_str) == Some("text"))
        .find_map(|c| c.get("text").and_then(Value::as_str));
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        let structured = result.get("structuredContent");
        let code = structured
            .and_then(|s| s.get("code"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let detail = structured
            .and_then(|s| s.get("message"))
            .and_then(Value::as_str)
            .or(text)
            .unwrap_or("");
        let short: String = detail.chars().take(200).collect();
        return Err(McpError::Failed(format!("tool error {code}: {short}")));
    }
    if let Some(structured) = result.get("structuredContent").filter(|v| v.is_object()) {
        return Ok(structured.clone());
    }
    text.and_then(|t| serde_json::from_str(t).ok())
        .ok_or_else(|| McpError::Failed("the tool result has no content".into()))
}

/// What a non-2xx status means.
fn status_error(response: &HttpResponse) -> McpError {
    match response.status {
        401 | 403 => McpError::SignIn(format!("status {}", response.status)),
        status => McpError::Failed(format!("status {status}")),
    }
}

/// One MCP session over HTTP, opened for one read and closed after it.
pub struct McpSession<'a, H> {
    http: &'a H,
    endpoint: String,
    token: &'a str,
    session_id: Option<String>,
    next_id: u64,
}

impl<'a, H: RemoteHttp> McpSession<'a, H> {
    /// `initialize`, then `notifications/initialized`.
    pub async fn open(http: &'a H, endpoint: String, token: &'a str) -> Result<Self, McpError> {
        let mut session = Self {
            http,
            endpoint,
            token,
            session_id: None,
            next_id: 1,
        };
        let params = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "pr-status", "title": "PR Status", "version": env!("CARGO_PKG_VERSION")},
        });
        let (response, id) = session.request("initialize", params).await?;
        session.session_id = response
            .header("mcp-session-id")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        result_of(response.header("content-type"), &response.body, id)?;
        let body = message(None, "notifications/initialized", Value::Null)?;
        let response = session.http.send(session.post(body)).await?;
        if !response.is_success() {
            return Err(status_error(&response));
        }
        Ok(session)
    }

    /// Calls tool `name` (which must be allowed) and returns its payload.
    pub async fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value, McpError> {
        let params = json!({"name": name, "arguments": arguments});
        let (response, id) = self.request("tools/call", params).await?;
        let result = result_of(response.header("content-type"), &response.body, id)?;
        tool_payload(&result)
    }

    /// Calls acting tool `name` (which must be on [`ACTING_CALLS`]) and
    /// returns its payload. The message is written only with `permit`.
    pub async fn call_acting_tool(
        &mut self,
        permit: &ActPermit,
        name: &str,
        arguments: Value,
    ) -> Result<Value, McpError> {
        let id = self.next_id;
        self.next_id += 1;
        let body = acting_message(permit, id, json!({"name": name, "arguments": arguments}))?;
        let response = self.http.send(self.post(body)).await?;
        if !response.is_success() {
            return Err(status_error(&response));
        }
        let result = result_of(response.header("content-type"), &response.body, id)?;
        tool_payload(&result)
    }

    /// Ends the session on the server. Best effort: a failure changes
    /// nothing for the read.
    pub async fn close(self) {
        let Some(session_id) = self.session_id.clone() else {
            return;
        };
        let mut req = self.base(Method::Delete, None);
        req.set_header("mcp-session-id", session_id);
        if let Err(e) = self.http.send(req).await {
            log::debug!("t3 remote: ending the MCP session failed: {e:?}");
        }
    }

    async fn request(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<(HttpResponse, u64), McpError> {
        let id = self.next_id;
        self.next_id += 1;
        let body = message(Some(id), method, params)?;
        let response = self.http.send(self.post(body)).await?;
        if !response.is_success() {
            return Err(status_error(&response));
        }
        Ok((response, id))
    }

    fn post(&self, body: String) -> HttpRequest {
        self.base(Method::Post, Some(body))
    }

    fn base(&self, method: Method, body: Option<String>) -> HttpRequest {
        let mut headers: Vec<(&'static str, String)> = vec![
            ("accept", "application/json, text/event-stream".into()),
            ("authorization", format!("Bearer {}", self.token)),
        ];
        if body.is_some() {
            headers.push(("content-type", "application/json".into()));
        }
        if let Some(session_id) = &self.session_id {
            headers.push(("mcp-session-id", session_id.clone()));
            headers.push(("mcp-protocol-version", PROTOCOL_VERSION.into()));
        }
        HttpRequest {
            method,
            url: self.endpoint.clone(),
            headers,
            body,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn only_the_allowed_calls_can_be_written() {
        assert!(message(Some(1), "initialize", json!({})).is_ok());
        assert!(message(None, "notifications/initialized", Value::Null).is_ok());
        assert!(
            message(
                Some(2),
                "tools/call",
                json!({"name": "t3_thread_list", "arguments": {}})
            )
            .is_ok()
        );
        assert!(
            message(
                Some(2),
                "tools/call",
                json!({"name": "t3_environment_read", "arguments": {}})
            )
            .is_ok()
        );
        assert!(
            message(
                Some(2),
                "tools/call",
                json!({"name": "t3_project_list", "arguments": {}})
            )
            .is_ok()
        );
        for (method, params) in [
            (
                "tools/call",
                json!({"name": "t3_thread_send", "arguments": {}}),
            ),
            // Starting a thread is never written without the permit.
            (
                "tools/call",
                json!({"name": "t3_thread_launch", "arguments": {}}),
            ),
            (
                "tools/call",
                json!({"name": "t3_thread_read", "arguments": {}}),
            ),
            ("tools/call", json!({"arguments": {}})),
            ("tools/list", json!({})),
            ("resources/read", json!({})),
            ("notifications/cancelled", json!({})),
            ("Initialize", json!({})),
        ] {
            assert!(
                matches!(
                    message(Some(3), method, params.clone()),
                    Err(McpError::Failed(_))
                ),
                "{method} {params}"
            );
        }
    }

    #[test]
    fn only_the_acting_calls_can_be_written_with_the_permit() {
        let permit = ActPermit::for_tests();
        let launch = json!({"name": "t3_thread_launch", "arguments": {"title": "x"}});
        assert!(is_acting(&launch));
        let written: Value =
            serde_json::from_str(&acting_message(&permit, 4, launch.clone()).unwrap()).unwrap();
        assert_eq!(
            written,
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": launch})
        );
        // Starting a thread is all that acts: no message to a thread, no
        // change to a project, and nothing that only reads goes this way.
        assert_eq!(ACTING_CALLS, ["t3_thread_launch"]);
        for tool in [
            "t3_thread_send",
            "t3_thread_interrupt",
            "t3_project_delete",
            "t3_project_update",
            "t3_thread_list",
        ] {
            let params = json!({"name": tool, "arguments": {}});
            assert!(!is_acting(&params), "{tool}");
            assert!(
                matches!(acting_message(&permit, 5, params), Err(McpError::Failed(_))),
                "{tool}"
            );
        }
        assert!(matches!(
            acting_message(&permit, 6, json!({"arguments": {}})),
            Err(McpError::Failed(_))
        ));
        // No acting tool is on the list of what is sent without a permit.
        for tool in ACTING_CALLS {
            assert!(!ALLOWED_CALLS.iter().any(|(_, t)| *t == Some(*tool)));
        }
    }

    #[test]
    fn messages_are_json_rpc() {
        let v: Value =
            serde_json::from_str(&message(Some(7), "initialize", json!({"a": 1})).unwrap())
                .unwrap();
        assert_eq!(
            v,
            json!({"jsonrpc": "2.0", "id": 7, "method": "initialize", "params": {"a": 1}})
        );
        let n: Value =
            serde_json::from_str(&message(None, "notifications/initialized", Value::Null).unwrap())
                .unwrap();
        assert_eq!(
            n,
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        );
    }

    #[test]
    fn reads_plain_json_answers() {
        let body = r#"{"jsonrpc":"2.0","id":3,"result":{"ok":true}}"#;
        assert_eq!(
            result_of(Some("application/json"), body, 3).unwrap(),
            json!({"ok": true})
        );
        assert!(result_of(Some("application/json"), body, 4).is_err());
        let batch = r#"[{"jsonrpc":"2.0","method":"notifications/message","params":{}},{"jsonrpc":"2.0","id":3,"result":{"n":1}}]"#;
        assert_eq!(
            result_of(Some("application/json"), batch, 3).unwrap(),
            json!({"n": 1})
        );
    }

    #[test]
    fn reads_sse_answers_with_comments_and_notifications() {
        let body = ": keepalive\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{}}\n\nid: 9\ndata: {\"jsonrpc\":\"2.0\",\r\ndata: \"id\":2,\"result\":{\"x\":[1]}}\r\n\r\n";
        assert_eq!(
            result_of(Some("text/event-stream; charset=utf-8"), body, 2).unwrap(),
            json!({"x": [1]})
        );
        // No trailing blank line.
        let tail = "data: {\"jsonrpc\":\"2.0\",\"id\":5,\"result\":{}}";
        assert_eq!(
            result_of(Some("text/event-stream"), tail, 5).unwrap(),
            json!({})
        );
        // Streamed without saying so.
        assert_eq!(result_of(None, tail, 5).unwrap(), json!({}));
    }

    #[test]
    fn rpc_errors_fail() {
        let body = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"no"}}"#;
        assert_eq!(
            result_of(Some("application/json"), body, 1),
            Err(McpError::Failed("error -32601: no".into()))
        );
        assert!(result_of(Some("application/json"), "<html>", 1).is_err());
    }

    #[test]
    fn tool_payload_prefers_structured_content() {
        let r = json!({"content": [{"type": "text", "text": "{\"a\":1}"}], "structuredContent": {"a": 2}});
        assert_eq!(tool_payload(&r).unwrap(), json!({"a": 2}));
        let text_only = json!({"content": [{"type": "text", "text": "{\"a\":1}"}]});
        assert_eq!(tool_payload(&text_only).unwrap(), json!({"a": 1}));
        let err = json!({"isError": true, "structuredContent": {"code": "capability_denied", "message": "no"}, "content": []});
        assert_eq!(
            tool_payload(&err),
            Err(McpError::Failed("tool error capability_denied: no".into()))
        );
        assert!(tool_payload(&json!({"content": []})).is_err());
    }
}
