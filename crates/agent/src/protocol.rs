use serde_json::{json, Map, Value};

/// How a session starts: the same choices the sidecar passes to the Agent SDK.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionOptions {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub resume: Option<String>,
    pub max_turns: Option<u32>,
    pub allowed_tools: Vec<String>,
    pub include_partial_messages: bool,
}

/// What the CLI writes, one JSON object per line.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// A session message: `system`, `assistant`, `user`, `result`, `stream_event` and the others the SDK forwards as they are.
    Message(Value),
    /// The CLI asks the host something, for example `can_use_tool`; it waits for a [`allow`] or [`deny`] with the same id.
    ControlRequest { request_id: String, request: Value },
    /// The answer to a control request the host sent.
    ControlResponse { request_id: String, response: Result<Value, String> },
    /// A line that is not JSON, kept so nothing the CLI says is lost.
    Unparsed(String),
}

const OUTPUT_FORMAT: [&str; 2] = ["--output-format", "stream-json"];
const INPUT_FORMAT: [&str; 2] = ["--input-format", "stream-json"];
const PERMISSIONS_OVER_STDIO: [&str; 2] = ["--permission-prompt-tool", "stdio"];

/// The arguments that make the CLI speak the stream-json protocol, ask permissions over stdio and apply the options.
pub fn cli_args(options: &SessionOptions) -> Vec<String> {
    let mut args: Vec<String> = OUTPUT_FORMAT.iter().chain(&["--verbose"]).chain(&INPUT_FORMAT).chain(&PERMISSIONS_OVER_STDIO).map(|arg| (*arg).to_owned()).collect();
    let mut pair = |flag: &str, value: &Option<String>| {
        if let Some(value) = value.as_deref().filter(|value| !value.is_empty()) {
            args.push(flag.to_owned());
            args.push(value.to_owned());
        }
    };
    pair("--model", &options.model);
    pair("--effort", &options.effort);
    pair("--permission-mode", &options.permission_mode);
    pair("--resume", &options.resume);
    pair("--max-turns", &options.max_turns.map(|turns| turns.to_string()));
    if !options.allowed_tools.is_empty() {
        args.push("--allowedTools".to_owned());
        args.push(options.allowed_tools.join(","));
    }
    if options.include_partial_messages {
        args.push("--include-partial-messages".to_owned());
    }
    args
}

/// A message the user sends.
pub fn user_message(text: &str) -> Value {
    json!({ "type": "user", "message": { "role": "user", "content": text } })
}

/// A control request from the host, for example `{"subtype":"interrupt"}`.
pub fn control_request(request_id: &str, request: Value) -> Value {
    json!({ "type": "control_request", "request_id": request_id, "request": request })
}

fn success(request_id: &str, response: Value) -> Value {
    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request_id, "response": response } })
}

/// Lets a tool call run, with its input unchanged or edited.
pub fn allow(request_id: &str, input: Value) -> Value {
    success(request_id, json!({ "behavior": "allow", "updatedInput": input }))
}

/// Refuses a tool call; the message is what Claude reads.
pub fn deny(request_id: &str, message: &str) -> Value {
    success(request_id, json!({ "behavior": "deny", "message": message }))
}

fn text(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// Reads one line the CLI wrote.
pub fn parse_line(line: &str) -> Incoming {
    let Ok(Value::Object(record)) = serde_json::from_str::<Value>(line) else {
        return Incoming::Unparsed(line.to_owned());
    };
    match record.get("type").and_then(Value::as_str) {
        Some("control_request") => match (text(&record, "request_id"), record.get("request")) {
            (Some(request_id), Some(request)) => Incoming::ControlRequest { request_id, request: request.clone() },
            _ => Incoming::Unparsed(line.to_owned()),
        },
        Some("control_response") => {
            let Some(response) = record.get("response").and_then(Value::as_object) else {
                return Incoming::Unparsed(line.to_owned());
            };
            let Some(request_id) = text(response, "request_id") else {
                return Incoming::Unparsed(line.to_owned());
            };
            let outcome = match response.get("subtype").and_then(Value::as_str) {
                Some("success") => Ok(response.get("response").cloned().unwrap_or(Value::Null)),
                _ => Err(text(response, "error").unwrap_or_else(|| "the control request failed".to_owned())),
            };
            Incoming::ControlResponse { request_id, response: outcome }
        }
        _ => Incoming::Message(Value::Object(record)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_speak_stream_json_and_carry_the_options() {
        let plain = cli_args(&SessionOptions::default());
        assert_eq!(plain, ["--output-format", "stream-json", "--verbose", "--input-format", "stream-json", "--permission-prompt-tool", "stdio"]);
        let options = SessionOptions { model: Some("haiku".into()), effort: Some(String::new()), resume: Some("abc".into()), max_turns: Some(3), allowed_tools: vec!["Read".into(), "Bash(git status)".into()], include_partial_messages: true, ..SessionOptions::default() };
        let args = cli_args(&options).join(" ");
        assert!(args.ends_with("--model haiku --resume abc --max-turns 3 --allowedTools Read,Bash(git status) --include-partial-messages"), "{args}");
    }

    #[test]
    fn reads_messages_control_requests_and_responses() {
        assert!(matches!(parse_line(r#"{"type":"assistant","message":{}}"#), Incoming::Message(_)));
        assert_eq!(
            parse_line(r#"{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash"}}"#),
            Incoming::ControlRequest { request_id: "r1".into(), request: json!({ "subtype": "can_use_tool", "tool_name": "Bash" }) }
        );
        assert_eq!(parse_line(r#"{"type":"control_response","response":{"subtype":"success","request_id":"h1","response":{"ok":true}}}"#), Incoming::ControlResponse { request_id: "h1".into(), response: Ok(json!({ "ok": true })) });
        assert_eq!(parse_line(r#"{"type":"control_response","response":{"subtype":"error","request_id":"h2","error":"no"}}"#), Incoming::ControlResponse { request_id: "h2".into(), response: Err("no".into()) });
        assert_eq!(parse_line("warning: something"), Incoming::Unparsed("warning: something".into()));
    }

    #[test]
    fn permission_answers_have_the_shape_the_cli_expects() {
        assert_eq!(allow("r1", json!({ "command": "ls" }))["response"]["response"], json!({ "behavior": "allow", "updatedInput": { "command": "ls" } }));
        assert_eq!(deny("r2", "not here")["response"], json!({ "subtype": "success", "request_id": "r2", "response": { "behavior": "deny", "message": "not here" } }));
        assert_eq!(control_request("h1", json!({ "subtype": "interrupt" }))["request"]["subtype"], "interrupt");
    }
}
