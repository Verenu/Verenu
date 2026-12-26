use super::*;

#[tokio::test]
async fn t3_skill_pull_negotiates_protocol_two_and_uses_ticket_rpc() {
    crate::legal_consent::enable_test_consent();
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        while !bytes.ends_with(b"\r\n\r\n") {
            let byte = stream.read_u8().await.unwrap();
            bytes.push(byte);
            assert!(bytes.len() < 8192);
        }
        let request = String::from_utf8(bytes).unwrap().to_ascii_lowercase();
        assert!(request.starts_with("post /api/auth/websocket-ticket/rpc "));
        assert!(request.contains("authorization: bearer synthetic-credential"));
        let body = r#"{"ticket":"synthetic-ticket","expiresAt":"2099-01-01T00:00:00Z"}"#;
        stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        drop(stream);
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_hdr_async(
            stream,
            |request: &tokio_tungstenite::tungstenite::handshake::server::Request, response| {
                assert!(request
                    .uri()
                    .to_string()
                    .contains("orchestrationProtocol=2"));
                assert!(request
                    .uri()
                    .to_string()
                    .contains("wsTicket=synthetic-ticket"));
                assert!(!request.uri().to_string().contains("synthetic-credential"));
                Ok(response)
            },
        )
        .await
        .unwrap();
        for method in ["server.refreshProviders", "server.getConfig"] {
            let request: Value =
                serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            assert_eq!(request["tag"], method);
            assert_eq!(request["_tag"], "Request");
            if method == "server.refreshProviders" {
                assert_eq!(request["payload"], json!({"omitProviders": true}));
            }
            let value = if method == "server.getConfig" {
                json!({"cwd":"/synthetic", "providers":[{"instanceId":"codex", "enabled":true, "skills":[{"name":"babysit-pr", "enabled":true}]}]})
            } else {
                json!(null)
            };
            socket.send(Message::Text(json!({"_tag":"Exit", "requestId":request["id"], "exit":{"_tag":"Success", "value":value}}).to_string().into())).await.unwrap();
        }
    });
    let catalogs = fetch_catalogs(&base, "synthetic-credential", "synthetic-env", true)
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(catalogs[0].skills[0].name, "babysit-pr");
}

#[tokio::test]
async fn t3_dictionary_sync_merges_into_shared_dictionary_and_writes_only_changes() {
    crate::legal_consent::enable_test_consent();
    use crate::system::t3_dictionary::Entry;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move {
        let mut updates = Vec::new();
        for round in 0..2 {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = [0u8; 4096];
            let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut buffer).await.unwrap();
            let body = r#"{"ticket":"t","expiresAt":"2099-01-01T00:00:00Z"}"#;
            tokio::io::AsyncWriteExt::write_all(&mut stream, format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            drop(stream);
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            // Round 0: T3 holds a native entry plus a stale Verenu entry. Round 1: already merged.
            let existing = if round == 0 {
                json!([{"term":"Kubernetes","aliases":[]},{"term":"Stale","aliases":[]}])
            } else {
                json!([{"term":"Kubernetes","aliases":[]},{"term":"Omarchy","aliases":["omar key"]}])
            };
            loop {
                let Some(Ok(message)) = socket.next().await else { break };
                let Ok(text) = message.to_text() else { continue };
                let request: Value = serde_json::from_str(text).unwrap();
                let value = match request["tag"].as_str().unwrap() {
                    "server.getSettings" => json!({"speechProjectCustomWords":existing}),
                    "server.updateSettings" => {
                        updates.push(request["payload"].clone());
                        json!({})
                    }
                    other => panic!("unexpected {other}"),
                };
                socket.send(Message::Text(json!({"_tag":"Exit","requestId":request["id"],"exit":{"_tag":"Success","value":value}}).to_string().into())).await.unwrap();
                if request["id"] == "2" || (round == 1 && request["id"] == "1") {
                    break;
                }
            }
        }
        updates
    });
    let wanted = [Entry { term: "Omarchy".into(), aliases: vec!["omar key".into()] }];
    let stale = [Entry { term: "Stale".into(), aliases: vec![] }];
    let first = sync_dictionary(&base, "tok", &["Stale".into()], &stale, &[], &wanted, |_| Ok(())).await.unwrap();
    assert_eq!(first.synced_terms, ["Omarchy"]);
    let second = sync_dictionary(&base, "tok", &first.synced_terms, &first.synced_entries, &[], &wanted, |_| Ok(())).await.unwrap();
    assert_eq!(second.skipped, 0);
    let updates = server.await.unwrap();
    assert_eq!(updates.len(), 1, "the unchanged second sync must not write");
    assert_eq!(
        updates[0],
        json!({"patch":{"speechProjectCustomWords":[{"term":"Kubernetes","aliases":[]},{"term":"Omarchy","aliases":["omar key"]}]}})
    );
}

#[test]
fn interrupted_dictionary_write_recovers_only_matching_entries() {
    use crate::system::t3_dictionary::{self, Entry};
    let pending = vec![
        Entry { term: "Written".into(), aliases: vec!["spoken".into()] },
        Entry { term: "Changed in T3".into(), aliases: vec!["old".into()] },
    ];
    let existing = vec![
        pending[0].clone(),
        Entry { term: "Changed in T3".into(), aliases: vec!["new".into()] },
        Entry { term: "Native".into(), aliases: vec![] },
    ];
    let owned = recovered_dictionary_ownership(&existing, &[], &[], &pending);
    assert_eq!(owned, ["Written"]);
    let recovered = t3_dictionary::merge(&existing, &owned, &[]);
    assert_eq!(recovered.entries, existing[1..]);
    let owned_after_t3_edit = recovered_dictionary_ownership(
        &existing, &["Changed in T3".into()], &pending[1..], &[],
    );
    assert!(owned_after_t3_edit.is_empty());
    let legacy = recovered_dictionary_ownership(&existing, &["Changed in T3".into()], &[], &[]);
    assert!(legacy.is_empty(), "a legacy term name cannot establish ownership");
}

#[test]
fn repeated_interruption_keeps_prior_pending_ownership() {
    use crate::system::t3_dictionary::{self, Entry};
    let entry = Entry { term: "Synthetic".into(), aliases: vec![] };
    let existing = vec![entry.clone()];
    let first_pending = vec![entry];
    let owned = recovered_dictionary_ownership(&existing, &[], &[], &first_pending);
    let deletion = t3_dictionary::merge(&existing, &owned, &[]);
    let second_pending = dictionary_recovery_entries(&existing, &owned, &deletion);
    let owned_after_restart = recovered_dictionary_ownership(&existing, &[], &[], &second_pending);
    assert!(t3_dictionary::merge(&existing, &owned_after_restart, &[]).entries.is_empty());
}

#[test]
fn pairing_supports_direct_hosted_and_websocket_links_without_retaining_secrets() {
    for link in [
        "https://example.test/pair#token=synthetic",
        "https://example.test/pair?token=synthetic",
        "https://app.t3.codes/pair?host=%2F%2Fexample.test#token=synthetic",
        "wss://example.test/pair#token=synthetic",
        "t3code://pair?pairingUrl=https%3A%2F%2Fexample.test%2Fpair%23token%3Dsynthetic",
        "t3code-nightly://pair?pairingUrl=https%3A%2F%2Fexample.test%2Fpair%23token%3Dsynthetic",
    ] {
        let target = parse_pairing_link(link).unwrap();
        assert_eq!(target.base_url.as_str(), "https://example.test/");
        assert_eq!(target.credential, "synthetic");
        assert!(target.base_url.query().is_none());
        assert!(target.base_url.fragment().is_none());
    }
    assert!(parse_pairing_link("http://127.0.0.1:1234/pair#token=synthetic").is_ok());
    for link in [
        "http://192.168.1.25:3773/pair#token=synthetic",
        "http://10.0.0.25:3773/pair#token=synthetic",
        "http://172.16.0.25:3773/pair#token=synthetic",
        "http://169.254.1.25:3773/pair#token=synthetic",
        "http://100.101.102.103:3773/pair#token=synthetic",
        "t3code://pair?pairingUrl=http%3A%2F%2F127.0.0.1%3A3773%2Fpair%23token%3Dsynthetic",
        "http://[::1]:3773/pair#token=synthetic",
        "http://[fd12::25]:3773/pair#token=synthetic",
        "ws://192.168.1.25:3773/pair#token=synthetic",
        "https://app.t3.codes/pair?host=http%3A%2F%2F192.168.1.25%3A3773#token=synthetic",
    ] {
        let target = parse_pairing_link(link).unwrap();
        assert_eq!(target.base_url.scheme(), "http");
        assert_eq!(target.credential, "synthetic");
        assert!(target.base_url.query().is_none());
        assert!(target.base_url.fragment().is_none());
    }
    for link in [
        "https://example.test/pair",
        "ftp://example.test/#token=x",
        "http://remote.test/#token=x",
        "http://8.8.8.8/#token=x",
        "http://100.128.0.1/#token=x",
        "t3code://pair",
        "t3code://thread?pairingUrl=https%3A%2F%2Fexample.test%2Fpair%23token%3Dx",
        "t3code://pair?pairingUrl=http%3A%2F%2F8.8.8.8%2Fpair%23token%3Dx",
        "http://[2001:db8::25]/#token=x",
        "https://user:password@example.test/#token=x",
    ] {
        assert!(parse_pairing_link(link).is_err());
    }
}

#[test]
fn provider_catalogs_follow_workspace_precedence_and_hide_noninvocable_skills() {
    let config = json!({"cwd":"/synthetic", "providers":[{
        "instanceId":"codex", "enabled":true, "skills":[{"name":"default-only","enabled":true}],
        "workspaceSnapshots":[{"cwd":"/synthetic", "skills":[
            {"name":"babysit-pr","enabled":true,"description":"Monitor PR","path":"/private/path/SKILL.md"},
            {"name":"disabled","enabled":false}, {"name":"agent-only","enabled":true,"userInvocable":false}
        ]}]
    }]});
    let catalogs = parse_catalogs(&config, "env").unwrap();
    assert_eq!(catalogs.len(), 1);
    assert_eq!(catalogs[0].skills.len(), 1);
    assert_eq!(catalogs[0].skills[0].name, "babysit-pr");
    assert!(!serde_json::to_string(&catalogs)
        .unwrap()
        .contains("private/path"));
    let mut changed = config.clone();
    changed["providers"][0]["workspaceSnapshots"][0]["skills"][0]["description"] = json!("Updated");
    assert_ne!(
        catalogs[0].revision,
        parse_catalogs(&changed, "env").unwrap()[0].revision
    );
}

#[test]
fn incomplete_same_cwd_workspace_snapshot_does_not_hide_default_catalog() {
    let config = json!({"cwd":"/synthetic", "providers":[{
        "instanceId":"codex", "enabled":true,
        "skills":[{"name":"default-only","enabled":true}],
        "workspaceSnapshots":[{"cwd":"/synthetic"}]
    }]});
    let catalogs = parse_catalogs(&config, "env").unwrap();
    assert_eq!(catalogs.len(), 1);
    assert_eq!(catalogs[0].skills.len(), 1);
    assert_eq!(catalogs[0].skills[0].name, "default-only");
}

/// Captured from `server.getConfig` on T3 Code 0.1.18 with a disposable home,
/// with paths replaced and the long description shortened to a repeat.
#[test]
fn t3_0_1_18_config_keeps_usable_skills_beside_ones_the_composer_cannot_name() {
    let config = json!({
        "cwd": "/synthetic",
        "providers": [{
            "instanceId": "claudeAgent", "driver": "claudeAgent", "displayName": "Claude",
            "enabled": true, "installed": true, "version": "2.1.353", "status": "error",
            "auth": {"status": "unauthenticated"}, "checkedAt": "2026-12-26T00:00:00.000Z",
            "models": [], "slashCommands": [], "skills": [],
            "workspaceSnapshots": [{
                "cwd": "/synthetic", "checkedAt": "2026-12-26T00:00:00.000Z", "slashCommands": [],
                "skills": [
                    {"name":"agent-only","description":"Hidden.","path":"/p","scope":"user","enabled":true,"userInvocable":false},
                    {"name":"babysit-pr","description":"Keep a pull request green.","path":"/p","scope":"user","enabled":true},
                    {"name":"disabled-here","description":"Off in settings.","path":"/p","scope":"user","enabled":true},
                    {"name":"dotted.name","description":"Dotted.","path":"/p","scope":"user","enabled":true},
                    {"name":"long-text","description":"wörd ".repeat(600),"path":"/p","scope":"user","enabled":true},
                    {"name":"project-skill","description":"Back on in one project.","path":"/p","scope":"user","enabled":true},
                    {"name":"user-only","description":"Only users.","path":"/p","scope":"user","enabled":true,"userInvocationOnly":true}
                ]
            }]
        }],
        "settings": {
            "disabledSkills": ["Disabled-Here", "project-skill"],
            "projectSettingsOverrides": {"project": {"disabledSkills": {"project-skill": false, "babysit-pr": true}}}
        }
    });
    let catalogs = parse_catalogs(&config, "env").unwrap();
    let names: Vec<_> = catalogs.iter().flat_map(|catalog| &catalog.skills).map(|skill| skill.name.as_str()).collect();
    assert_eq!(names, ["babysit-pr", "long-text", "project-skill", "user-only"]);
    let long = catalogs[0].skills.iter().find(|skill| skill.name == "long-text").unwrap();
    assert!(long.description.as_ref().unwrap().len() <= 2_000);
}
