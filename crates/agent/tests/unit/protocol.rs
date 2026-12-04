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
