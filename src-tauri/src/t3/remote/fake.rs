//! A scripted stand-in for the network, for tests. It answers by method and
//! path, records every request, and can play a small T3 Code MCP server.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::http::{HttpError, HttpRequest, HttpResponse, Method, RemoteHttp};

type Handler = Arc<dyn Fn(&HttpRequest) -> Result<HttpResponse, HttpError> + Send + Sync>;

#[derive(Default)]
pub struct FakeHttp {
    routes: Mutex<Vec<(Method, String, Handler)>>,
    pub sent: Mutex<Vec<HttpRequest>>,
}

impl FakeHttp {
    pub fn new() -> Self {
        Self::default()
    }

    /// Answers `method` on `path` (no origin). A later route for the same
    /// pair wins.
    pub fn on(
        &self,
        method: Method,
        path: &str,
        handler: impl Fn(&HttpRequest) -> Result<HttpResponse, HttpError> + Send + Sync + 'static,
    ) {
        self.routes
            .lock()
            .unwrap()
            .push((method, path.to_owned(), Arc::new(handler)));
    }

    /// The JSON-RPC methods posted, with the tool for `tools/call`.
    pub fn rpc_sent(&self) -> Vec<String> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.method == Method::Post && r.url.ends_with("/mcp"))
            .filter_map(|r| serde_json::from_str::<Value>(r.body.as_deref()?).ok())
            .map(|v| {
                let method = v["method"].as_str().unwrap_or("").to_owned();
                match v["params"]["name"].as_str() {
                    Some(tool) => format!("{method}:{tool}"),
                    None => method,
                }
            })
            .collect()
    }

    /// The `arguments` of every `tools/call` of `tool`.
    pub fn tool_args(&self, tool: &str) -> Vec<Value> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .filter_map(|r| serde_json::from_str::<Value>(r.body.as_deref()?).ok())
            .filter(|v| v["params"]["name"] == tool)
            .map(|v| v["params"]["arguments"].clone())
            .collect()
    }

    /// Plays T3 Code's MCP endpoint: sessions, notifications, and `tools`
    /// answering each tool call by name and arguments.
    pub fn mcp_server(&self, tools: impl Fn(&str, &Value) -> Value + Send + Sync + 'static) {
        self.on(Method::Post, "/mcp", move |req| {
            let msg: Value = serde_json::from_str(req.body.as_deref().unwrap_or("")).unwrap();
            let method = msg["method"].as_str().unwrap_or("");
            match method {
                "initialize" => {
                    let mut res = json_response(
                        200,
                        json!({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "T3 Code", "version": "0"}}}),
                    );
                    res.headers.push(("mcp-session-id".into(), "session-1".into()));
                    Ok(res)
                }
                "notifications/initialized" => Ok(HttpResponse {
                    status: 202,
                    headers: vec![],
                    body: String::new(),
                }),
                "tools/call" => {
                    assert_eq!(req.header("mcp-session-id"), Some("session-1"));
                    let name = msg["params"]["name"].as_str().unwrap_or("");
                    let result = tools(name, &msg["params"]["arguments"]);
                    Ok(json_response(200, json!({"jsonrpc": "2.0", "id": msg["id"], "result": result})))
                }
                other => panic!("unexpected MCP method {other}"),
            }
        });
        self.on(Method::Delete, "/mcp", |_| {
            Ok(HttpResponse {
                status: 204,
                headers: vec![],
                body: String::new(),
            })
        });
    }
}

impl RemoteHttp for FakeHttp {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        self.sent.lock().unwrap().push(request.clone());
        let path = url::Url::parse(&request.url)
            .map(|u| u.path().to_owned())
            .unwrap_or_default();
        let handler = self
            .routes
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(m, p, _)| *m == request.method && *p == path)
            .map(|(_, _, h)| Arc::clone(h));
        match handler {
            Some(h) => h(&request),
            None => Ok(HttpResponse {
                status: 404,
                headers: vec![],
                body: String::new(),
            }),
        }
    }
}

pub fn json_response(status: u16, body: Value) -> HttpResponse {
    HttpResponse {
        status,
        headers: vec![("content-type".into(), "application/json".into())],
        body: body.to_string(),
    }
}

/// A tool result carrying `payload` as structured content.
pub fn tool_ok(payload: Value) -> Value {
    json!({"content": [{"type": "text", "text": payload.to_string()}], "structuredContent": payload, "isError": false})
}
