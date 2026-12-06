use super::*;

const PATH: &str = "/mcp/abc";

#[test]
fn only_posts_to_the_secret_path_reach_the_tools() {
    assert_eq!(route("POST", "/other", PATH, "{}").map_err(|reply| reply.status), Err(404));
    assert_eq!(route("GET", PATH, PATH, "").map_err(|reply| reply.status), Err(405));
    assert_eq!(route("POST", PATH, PATH, "not json").map_err(|reply| reply.status), Err(400));
}

#[test]
fn a_notification_is_accepted_without_an_answer() {
    assert_eq!(route("POST", PATH, PATH, r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).map_err(|reply| reply.status), Err(202));
}

#[test]
fn a_request_is_handed_to_the_tool_server() {
    let message = route("POST", PATH, PATH, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).expect("a message");
    assert_eq!(message["method"], json!("tools/list"));
}

#[test]
fn a_reply_carries_its_length_and_closes_the_connection() {
    let bytes = HttpReply { status: 200, reason: "OK", body: "{}".into() }.to_bytes();
    let text = String::from_utf8(bytes).expect("utf-8");
    assert!(text.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(text.contains("Content-Length: 2\r\n"));
    assert!(text.contains("Connection: close\r\n"));
    assert!(text.ends_with("\r\n\r\n{}"));
}
