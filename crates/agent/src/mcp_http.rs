//! A local MCP endpoint over HTTP for a chat's in-process tool server. OpenCode cannot host the SDK servers Claude Code
//! chats use, so its chats reach the same tools, such as the pipeline tools, through this endpoint. It listens on the
//! loopback address only, under a random path, and answers JSON-RPC posts with JSON (MCP's Streamable HTTP transport
//! without server-sent events).

use std::sync::Arc;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::stop::StopHandle;
use crate::tools::{answer_message, ChatToolServer};

const LOOPBACK: &str = "127.0.0.1:0";
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
const MAX_HEADER_LINES: usize = 100;
const CONTENT_LENGTH: &str = "content-length";

/// One HTTP response the endpoint writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpReply {
    pub status: u16,
    pub reason: &'static str,
    pub body: String,
}

impl HttpReply {
    fn new(status: u16, reason: &'static str, body: String) -> Self {
        Self { status, reason, body }
    }

    /// The bytes on the wire; the connection closes after every reply.
    pub fn to_bytes(&self) -> Vec<u8> {
        let content_type = if self.body.is_empty() { "" } else { "Content-Type: application/json\r\n" };
        format!("HTTP/1.1 {} {}\r\n{content_type}Content-Length: {}\r\nConnection: close\r\n\r\n{}", self.status, self.reason, self.body.len(), self.body).into_bytes()
    }
}

/// What the endpoint does with a request before any tool runs: `Ok` is the JSON-RPC message to answer, `Err` the
/// reply to send as it is.
pub fn route(method: &str, path: &str, expected_path: &str, body: &str) -> Result<Value, HttpReply> {
    if path != expected_path {
        return Err(HttpReply::new(404, "Not Found", String::new()));
    }
    if method != "POST" {
        return Err(HttpReply::new(405, "Method Not Allowed", String::new()));
    }
    let message: Value = serde_json::from_str(body)
        .map_err(|error| HttpReply::new(400, "Bad Request", json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": error.to_string() } }).to_string()))?;
    if message.get("id").is_none_or(Value::is_null) {
        return Err(HttpReply::new(202, "Accepted", String::new()));
    }
    Ok(message)
}

/// A running endpoint; dropping it stops it.
pub struct McpHttpBridge {
    url: String,
    stop: StopHandle,
    task: JoinHandle<()>,
}

impl McpHttpBridge {
    /// Starts an endpoint for `server` on a free loopback port.
    pub async fn serve(server: Arc<dyn ChatToolServer>) -> std::io::Result<Self> {
        let listener = TcpListener::bind(LOOPBACK).await?;
        let path = format!("/mcp/{}", uuid::Uuid::new_v4().simple());
        let url = format!("http://{}{path}", listener.local_addr()?);
        let stop = StopHandle::new();
        let calls = stop.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let server = Arc::clone(&server);
                let path = path.clone();
                let calls = calls.clone();
                tokio::spawn(async move {
                    let _ = answer(stream, server.as_ref(), &path, &calls).await;
                });
            }
        });
        Ok(Self { url, stop, task })
    }

    /// The endpoint's address.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The ACP `mcpServers` entry that offers the endpoint to OpenCode under `name`.
    pub fn acp_entry(&self, name: &str) -> Value {
        json!({ "type": "http", "name": name, "url": self.url, "headers": [] })
    }
}

impl Drop for McpHttpBridge {
    fn drop(&mut self) {
        self.stop.stop();
        self.task.abort();
    }
}

async fn answer(stream: TcpStream, server: &dyn ChatToolServer, expected_path: &str, calls: &StopHandle) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    reader.read_line(&mut request_line).await?;
    let mut parts = request_line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or_default().to_owned(), parts.next().unwrap_or_default().to_owned());
    let mut length = 0usize;
    for _ in 0..MAX_HEADER_LINES {
        let mut line = String::new();
        if reader.read_line(&mut line).await? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case(CONTENT_LENGTH) {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let reply = if length > MAX_BODY_BYTES {
        HttpReply::new(413, "Payload Too Large", String::new())
    } else {
        let mut body = vec![0u8; length];
        reader.read_exact(&mut body).await?;
        match route(&method, &path, expected_path, &String::from_utf8_lossy(&body)) {
            Ok(message) => HttpReply::new(200, "OK", answer_message(server, &message, calls.signal()).await.to_string()),
            Err(reply) => reply,
        }
    };
    let mut stream = reader.into_inner();
    stream.write_all(&reply.to_bytes()).await?;
    stream.shutdown().await
}

#[cfg(test)]
#[path = "../tests/unit/mcp_http.rs"]
mod tests;
