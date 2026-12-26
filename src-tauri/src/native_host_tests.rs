use super::*;

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SESSION: &str = "11111111-2222-4333-8444-555555555555";

fn frame(body: &[u8]) -> Vec<u8> {
    [&(body.len() as u32).to_ne_bytes()[..], body].concat()
}

fn error_code(message: Value) -> &'static str {
    parse_request(message.to_string().as_bytes()).1.unwrap_err().code
}

/// Hands out one byte at a time, like a slow pipe.
struct Trickle(io::Cursor<Vec<u8>>);
impl Read for Trickle {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let end = buffer.len().min(1);
        self.0.read(&mut buffer[..end])
    }
}

#[test]
fn only_our_extension_may_start_the_host() {
    assert_eq!(requested_origin([""; 0]), Origin::None);
    assert_eq!(requested_origin(["--verenu-hotkey-release"]), Origin::None);
    assert_eq!(requested_origin([EXTENSION_ORIGIN]), Origin::Allowed);
    assert_eq!(requested_origin([EXTENSION_ORIGIN, "--parent-window=42"]), Origin::Allowed);
    for other in [
        "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/",
        "chrome-extension://dljgkicopabbnkkpdlfchhcoaafimjfc",
        "chrome-extension://dljgkicopabbnkkpdlfchhcoaafimjfc/x",
        "chrome-extension://",
    ] {
        assert_eq!(requested_origin([other]), Origin::Refused, "{other}");
        assert_eq!(requested_origin([EXTENSION_ORIGIN, other]), Origin::Refused, "{other}");
    }
}

#[test]
fn frames_survive_partial_reads_and_reject_bad_lengths() {
    let mut input = Trickle(io::Cursor::new([frame(b"{\"a\":1}"), frame(b""), frame(b"xy")].concat()));
    for expected in [&b"{\"a\":1}"[..], b"", b"xy"] {
        assert!(matches!(read_frame(&mut input), Frame::Message(body) if body == expected));
    }
    assert!(matches!(read_frame(&mut input), Frame::Closed));

    assert!(matches!(read_frame(&mut &frame(&vec![b' '; MAX_FRAME])[..]), Frame::Message(_)));
    assert!(matches!(read_frame(&mut &(MAX_FRAME as u32 + 1).to_ne_bytes()[..]), Frame::TooLarge));
    assert!(matches!(read_frame(&mut &u32::MAX.to_ne_bytes()[..]), Frame::TooLarge));
    assert!(matches!(read_frame(&mut &[1, 0][..]), Frame::Closed));
    assert!(matches!(read_frame(&mut &frame(b"cut short")[..8]), Frame::Closed));
}

#[test]
fn garbage_and_unknown_operations_get_fixed_errors() {
    for garbage in [&b""[..], b"not json", b"[]", b"\xff\xfe", b"{}", b"{\"id\":7,\"op\":\"hello\"}", b"{\"id\":\"\",\"op\":\"hello\"}"] {
        let (id, outcome) = parse_request(garbage);
        assert_eq!((id.as_str(), outcome.unwrap_err().code), ("", "invalid"));
    }
    for op in [json!("invoke"), json!("Hello"), json!("/v1/invoke"), json!(null), json!(1)] {
        assert_eq!(error_code(json!({"id": "1", "op": op})), "unknown_op");
    }
    assert_eq!(error_code(json!({"id": "1"})), "unknown_op");
}

#[test]
fn every_field_is_validated_and_never_echoed() {
    let good = json!({"id": "1", "op": "status", "token": TOKEN, "session": SESSION, "since": 3, "wait_ms": 25000});
    assert!(parse_request(good.to_string().as_bytes()).1.is_ok());
    for (key, value) in [
        ("token", json!("short")),
        ("token", json!(TOKEN.replace('0', "g"))),
        ("token", json!(null)),
        ("session", json!("../../invoke")),
        ("session", json!(SESSION.replace('-', ""))),
        ("since", json!(-1)),
        ("wait_ms", json!(25001)),
        ("wait_ms", json!("5")),
        ("command", json!("get_all_settings")),
    ] {
        let mut request = good.clone();
        request[key] = value;
        let error = parse_request(request.to_string().as_bytes()).1.unwrap_err();
        assert_eq!(error.code, "invalid", "{key}");
        assert!(!error.message.contains(TOKEN) && !error.message.contains(SESSION));
    }
    assert_eq!(error_code(json!({"id": "1", "op": "hello", "token": TOKEN})), "invalid");
    assert_eq!(error_code(json!({"id": "1", "op": "pair", "token": TOKEN, "scopes": ["metadata"]})), "invalid");
}

#[test]
fn sites_are_bare_host_names() {
    for site in ["chatgpt.com", "a-b.example", "localhost:3000", "127.0.0.1"] {
        assert!(valid_site(site), "{site}");
    }
    for site in ["", "https://chatgpt.com", "chatgpt.com/c/1", "Chatgpt.com", "a b", "a:", "a:x", "a:99999", "a:+80", ":80", "é.com", &"a".repeat(254)] {
        assert!(!valid_site(site), "{site}");
    }
}

#[test]
fn operations_map_to_a_fixed_set_of_endpoints() {
    let call = |request: Value| {
        parse_request(request.to_string().as_bytes()).1.unwrap().call().map(|call| (call.path, call.bearer, call.body))
    };
    assert_eq!(call(json!({"id": "1", "op": "hello"})), None);
    let (path, bearer, body) = call(json!({"id": "1", "op": "pair", "token": TOKEN})).unwrap();
    assert_eq!((path, bearer), ("/v1/authorize", false));
    assert_eq!(body["client"], json!({"name": "Verenu for Chrome", "kind": "browser_extension", "scopes": ["dictation"]}));
    assert_eq!(body["persistent"], true);
    for (op, expected) in [("pair_status", "/v1/authorization-status"), ("unpair", "/v1/revoke")] {
        assert_eq!(call(json!({"id": "1", "op": op, "token": TOKEN})), Some((expected, false, json!({"token": TOKEN}))));
    }
    assert_eq!(call(json!({"id": "1", "op": "ready", "token": TOKEN})), Some(("/v1/dictation/ready", true, json!({}))));
    assert_eq!(
        call(json!({"id": "1", "op": "start", "token": TOKEN, "site": "chatgpt.com"})),
        Some(("/v1/dictation/start", true, json!({"site": "chatgpt.com"})))
    );
    for (op, expected) in [("status", "/v1/dictation/status"), ("stop", "/v1/dictation/stop"), ("cancel", "/v1/dictation/cancel")] {
        assert_eq!(
            call(json!({"id": "1", "op": op, "token": TOKEN, "session": SESSION})),
            Some((expected, true, json!({"session": SESSION})))
        );
    }
}

#[test]
fn only_finished_text_may_use_a_large_frame() {
    let size = |outcome| reply_frame("1", outcome).len();
    let text = "a".repeat(200 * 1024);
    assert!(size(Ok(json!({"state": "done", "text": text}))) > text.len());
    for outcome in [json!({"state": "recording", "text": text}), json!({"state": "done", "text": "a".repeat(MAX_TEXT_FRAME)})] {
        let frame = reply_frame("1", Ok(outcome));
        let reply: Value = serde_json::from_slice(&frame[4..]).unwrap();
        assert_eq!((&reply["ok"], &reply["error"]["code"]), (&json!(false), &json!("internal")));
    }
}

#[test]
fn server_errors_keep_known_codes_and_drop_tokens() {
    let error = http_failure(409, json!({"error": "Not ready", "code": "not_ready", "reason": "mic_unavailable"}), TOKEN);
    assert_eq!((error.code, error.reason.as_deref()), ("not_ready", Some("mic_unavailable")));
    assert_eq!(http_failure(409, json!({"error": "Another approval is pending"}), TOKEN).code, "busy");
    assert_eq!(http_failure(401, json!({"code": "surprise"}), TOKEN).code, "unauthorized");
    assert_eq!(http_failure(502, Value::Null, TOKEN).code, "internal");
    let error = http_failure(500, json!({"error": format!("bad {TOKEN}")}), TOKEN);
    assert!(!error.message.contains(TOKEN));
}

#[test]
fn proof_is_standard_hmac_sha256() {
    // RFC 4231, test case 2.
    assert_eq!(
        server_proof("Jefe", "what do ya want for nothing?"),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    let proof = server_proof(TOKEN, "00112233445566778899aabbccddeeff");
    assert!(same_proof(&proof, &proof));
    for wrong in ["", &proof[1..], &proof.replace(&proof[..1], "x"), &server_proof(TOKEN, "00112233445566778899aabbccddeef0")] {
        assert!(!same_proof(&proof, wrong));
    }
}
