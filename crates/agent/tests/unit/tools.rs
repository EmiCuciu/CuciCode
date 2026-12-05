use super::*;

struct Echo;

impl ChatToolServer for Echo {
    fn name(&self) -> String {
        "echo_server".to_owned()
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec { name: "echo".to_owned(), description: "Echoes".to_owned(), input_schema: json!({ "type": "object" }) }]
    }

    fn call(&self, _tool: &str, input: Value, _stop: StopSignal) -> BoxFuture<ToolOutput> {
        Box::pin(async move {
            match input["fail"].as_bool() {
                Some(true) => ToolOutput::error("failed"),
                _ => ToolOutput::text(input["text"].as_str().unwrap_or_default()),
            }
        })
    }
}

async fn ask(message: Value) -> Value {
    answer_message(&Echo, &message, StopSignal::never()).await
}

#[tokio::test]
async fn answers_initialize_with_the_requested_protocol_version_and_the_server_info() {
    let answer = ask(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } })).await;
    assert_eq!(
        answer,
        json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": "2024-11-05", "capabilities": { "tools": {} }, "serverInfo": { "name": "echo_server", "version": "1.0.0" } } })
    );
}

#[tokio::test]
async fn lists_tools_and_runs_one() {
    let listed = ask(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).await;
    assert_eq!(listed["result"]["tools"][0], json!({ "name": "echo", "description": "Echoes", "inputSchema": { "type": "object" } }));
    let called = ask(json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "echo", "arguments": { "text": "hi" } } })).await;
    assert_eq!(called["result"], json!({ "content": [{ "type": "text", "text": "hi" }] }));
    let failed = ask(json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "echo", "arguments": { "fail": true } } })).await;
    assert_eq!(failed["result"]["isError"], true);
}

#[tokio::test]
async fn refuses_unknown_tools_and_methods_and_acknowledges_notifications() {
    let tool = ask(json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "nope" } })).await;
    assert_eq!(tool["error"]["code"], -32602);
    let method = ask(json!({ "jsonrpc": "2.0", "id": 6, "method": "prompts/list" })).await;
    assert_eq!(method["error"]["code"], -32601);
    assert_eq!(ask(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await, json!({ "jsonrpc": "2.0", "id": 0, "result": {} }));
    assert_eq!(ask(json!({ "jsonrpc": "2.0", "id": 7, "method": "ping" })).await["result"], json!({}));
}

#[test]
fn names_tools_the_way_the_model_calls_them_and_declares_servers_as_sdk() {
    assert_eq!(tool_names(&Echo), ["mcp__echo_server__echo"]);
    assert_eq!(mcp_config(&["a".to_owned()]), json!({ "mcpServers": { "a": { "type": "sdk", "name": "a" } } }));
}
