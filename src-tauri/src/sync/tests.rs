use anyhow::Result;
use serde_json::json;
use std::net::IpAddr;

use super::engine::{self, SyncHost, SYNCABLE_SETTINGS};
use super::protocol::Message;
use super::store as sync_store;
use crate::data::db;
use crate::DbHandle;

#[path = "regression_tests.rs"]
mod regression_tests;

#[path = "sync_work_tests.rs"]
mod sync_work_tests;

#[path = "device_tests.rs"]
mod device_tests;

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an isolated Xvfb display"]
async fn deletion_but_not_skip_cancels_inflight_model_download_and_sync() {
    use std::sync::atomic::Ordering;
    use tauri::Manager;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::time::{timeout, Duration};

    const CHILD: &str = "VERENU_SKIP_INFLIGHT_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "sync::tests::deletion_but_not_skip_cancels_inflight_model_download_and_sync", "--ignored", "--nocapture"])
            .env(CHILD, "1")
            .status().unwrap();
        assert!(status.success(), "isolated deletion test failed");
        return;
    }

    let root = std::env::temp_dir().join(format!("verenu-skip-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    std::env::set_var("VERENU_APP_DATA_DIR_OVERRIDE", &root);
    let settings = crate::data::store::SettingsHandle::empty_for_test(root.join("settings.json"));
    settings.set(crate::legal_consent::ACCEPTED_TERMS, json!(crate::legal_consent::TERMS_VERSION)).unwrap();
    settings.set(crate::legal_consent::ACCEPTED_PRIVACY, json!(crate::legal_consent::PRIVACY_VERSION)).unwrap();
    crate::legal_consent::install_network_settings(settings.clone());

    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    let app = tauri::Builder::default().any_thread().build(context).unwrap();
    let handle = app.handle().clone();
    app.manage(settings);
    let download_manager = crate::local_stt::LocalTranscriptionManager::new();
    app.manage(download_manager.clone());
    let local_id = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    let peer_id = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
    let db = db::open(":memory:").unwrap();
    sync_store::ensure_self_identity(&db.lock().unwrap(), local_id, "Fixture").unwrap();
    let sync = super::manager::SyncManager::isolated_for_test(handle.clone(), db.clone(), root.clone());
    app.manage(sync.clone());

    let download_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url: &'static str = Box::leak(format!("http://{}/model", download_listener.local_addr().unwrap()).into_boxed_str());
    let mut manifest = crate::local_stt::model::built_in_model_manifests().into_iter().next().unwrap();
    manifest.id = "skip-fixture";
    manifest.filename = "skip-fixture.bin";
    manifest.install_name = "skip-fixture.bin";
    manifest.url = Some(url);
    manifest.sha256 = None;
    manifest.is_directory = false;
    manifest.engine_type = crate::local_stt::model::LocalSttEngineType::Whisper;
    let (cancel, download) = download_manager.start_fixture_download(handle.clone(), manifest.clone(), root.clone());
    let (mut download_server, _) = timeout(Duration::from_secs(10), download_listener.accept()).await.unwrap().unwrap();
    let mut request = [0; 4096];
    assert!(timeout(Duration::from_secs(10), download_server.read(&mut request)).await.unwrap().unwrap() > 0);
    download_server.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1048576\r\nConnection: close\r\n\r\nx").await.unwrap();

    let sync_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut client = TcpStream::connect(sync_listener.local_addr().unwrap()).await.unwrap();
    let (mut sync_server, _) = sync_listener.accept().await.unwrap();
    sync.inner.sessions.lock().unwrap().insert(peer_id.into());
    let active = sync.inner.clone();
    let sync_db = db.clone();
    let peer = peer_of(peer_id);
    let session = tokio::spawn(async move {
        let result = engine::run_session(&sync_db, &TestHost::new(local_id), &mut client, true, &peer).await;
        active.sessions.lock().unwrap().remove(peer_id);
        result
    });
    let length = timeout(Duration::from_secs(10), sync_server.read_u32()).await.unwrap().unwrap() as usize;
    let mut hello = vec![0; length];
    sync_server.read_exact(&mut hello).await.unwrap();
    assert!(matches!(serde_json::from_slice::<Message>(&hello).unwrap(), Message::Hello(_)));

    let state = timeout(Duration::from_secs(10), crate::legal_consent::skip_legal(handle.clone())).await.unwrap().unwrap();
    assert_eq!(serde_json::to_value(state).unwrap()["status"], "skipped");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!cancel.load(Ordering::Acquire) && !download.is_finished() && !session.is_finished(), "skipping the terms stops neither");
    let _network_stop = timeout(Duration::from_secs(10), crate::legal_consent::stop_network(&handle)).await.unwrap().unwrap();
    assert!(cancel.load(Ordering::Acquire));
    assert!(download.await.unwrap().is_err());
    assert!(session.await.unwrap().is_err());
    assert!(sync.inner.sessions.lock().unwrap().is_empty());
    let mut byte = [0; 1];
    assert_eq!(timeout(Duration::from_secs(3), sync_server.read(&mut byte)).await.unwrap().unwrap(), 0);
    assert_eq!(timeout(Duration::from_secs(3), download_server.read(&mut byte)).await.unwrap().unwrap(), 0);
    let (_, retry) = download_manager.start_fixture_download(handle, manifest, root.clone());
    assert!(retry.await.unwrap().is_err());
    assert!(timeout(Duration::from_millis(250), download_listener.accept()).await.is_err());
    assert!(timeout(Duration::from_millis(250), sync_listener.accept()).await.is_err());
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn transcription_wire_payload_omits_nulls_with_a_strict_byte_budget() {
    let row = engine::TranscriptionRow {
        raw_text: "hello".into(),
        clean_text: "Hello.".into(),
        words: 1,
        spoken_words: None,
        duration_ms: 1000,
        api_used: "local".into(),
        app_name: None,
        website_domain: None,
        context_uuid: None,
        created_at: "2026-01-01 00:00:00".into(),
        activity_day: None,
        activity_hour: None,
    };
    let encoded = serde_json::to_vec(&row).unwrap();
    assert_eq!(encoded, br#"{"raw_text":"hello","clean_text":"Hello.","words":1,"duration_ms":1000,"api_used":"local","created_at":"2026-01-01 00:00:00"}"#);
    let decoded: engine::TranscriptionRow = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(decoded.clean_text, row.clean_text);
    assert!(decoded.spoken_words.is_none() && decoded.app_name.is_none() && decoded.context_uuid.is_none());
    assert!(decoded.activity_day.is_none() && decoded.activity_hour.is_none());
    let mut legacy: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    for field in ["spoken_words", "app_name", "context_uuid", "activity_day", "activity_hour"] {
        legacy[field] = serde_json::Value::Null;
    }
    let decoded_legacy: engine::TranscriptionRow = serde_json::from_value(legacy).unwrap();
    assert!(decoded_legacy.spoken_words.is_none() && decoded_legacy.context_uuid.is_none());

    let mut populated = row;
    populated.spoken_words = Some(0);
    populated.app_name = Some(String::new());
    populated.context_uuid = Some("context".into());
    populated.activity_day = Some("2026-01-01".into());
    populated.activity_hour = Some(0);
    let decoded: engine::TranscriptionRow =
        serde_json::from_slice(&serde_json::to_vec(&populated).unwrap()).unwrap();
    assert_eq!(decoded.spoken_words, Some(0));
    assert_eq!(decoded.app_name.as_deref(), Some(""));
    assert_eq!(decoded.context_uuid.as_deref(), Some("context"));
    assert_eq!(decoded.activity_day.as_deref(), Some("2026-01-01"));
    assert_eq!(decoded.activity_hour, Some(0));
}

#[test]
fn t3_skill_opt_out_syncs_with_contexts_and_old_payloads_omit_it() {
    let a = test_db("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
    let b = test_db("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb");
    let context =
        db::insert_context_returning(&a, "T3 skills sync", None, None, None, None, false).unwrap();
    db::update_context_t3_skill_mentions(&a, context.id, false).unwrap();
    db::update_context_t3_skill_mentions(&a, db::EVERYWHERE_CONTEXT_ID, false).unwrap();
    exchange(&a, &b);
    let rows = db::query_contexts(&b).unwrap();
    assert!(
        rows.iter()
            .find(|c| c.name == "T3 skills sync")
            .unwrap()
            .t3_skill_mentions_disabled
    );
    assert!(
        rows.iter()
            .find(|c| c.is_everywhere)
            .unwrap()
            .t3_skill_mentions_disabled
    );
    let old: engine::ContextAggregate = serde_json::from_value(
        json!({"name": "Old context", "created_at": "2026-01-01", "updated_at": "2026-01-01"}),
    )
    .unwrap();
    assert_eq!(old.t3_skill_mentions_disabled, None);
}

#[test]
fn paste_chunks_context_sync_preserves_desktop_preference() {
    let a = test_db("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
    let b = test_db("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb");
    db::insert_context_with_delivery(&a, "CLI chunks sync", None, None, None, None, false, true).unwrap();
    db::update_context_paste_in_chunks(&a, db::EVERYWHERE_CONTEXT_ID, true).unwrap();
    exchange(&a, &b);
    let rows = db::query_contexts(&b).unwrap();
    assert!(rows.iter().find(|c| c.name == "CLI chunks sync").unwrap().paste_in_chunks);
    assert!(rows.iter().find(|c| c.is_everywhere).unwrap().paste_in_chunks);
    let old: engine::ContextAggregate = serde_json::from_value(json!({
        "name": "Old context", "created_at": "2026-01-01", "updated_at": "2026-01-01"
    }))
    .unwrap();
    assert!(!old.paste_in_chunks);
}

#[test]
fn imported_settings_and_counter_only_gossip_queue_relay_without_log_changes() {
    use super::manager::ChangeStamp;
    let db = db::open(":memory:").unwrap();
    let conn = db.lock().unwrap();
    let initial = ChangeStamp::read(&conn).unwrap();
    let log = sync_store::max_log_seq(&conn).unwrap();
    sync_store::set_setting_stamp(&conn, "default_tone", 100, "origin-a").unwrap();
    let setting = ChangeStamp::read(&conn).unwrap();
    assert_ne!(initial, setting);
    sync_store::set_setting_stamp(&conn, "default_tone", 100, "origin-b").unwrap();
    let tied = ChangeStamp::read(&conn).unwrap();
    assert_ne!(setting, tied, "same-time origin tie breaks must also relay");
    sync_store::upsert_remote_stats(&conn, &sync_store::DeviceStats {
        device_id: "origin-a".into(), total_words: 3, dictionary_fixes: 1,
    }).unwrap();
    let counters = ChangeStamp::read(&conn).unwrap();
    assert_ne!(tied, counters);
    sync_store::upsert_remote_stats(&conn, &sync_store::DeviceStats {
        device_id: "origin-a".into(), total_words: 1, dictionary_fixes: 0,
    }).unwrap();
    assert_eq!(counters, ChangeStamp::read(&conn).unwrap(), "stale gossip must not create a relay loop");
    conn.execute("INSERT INTO vocabulary_policy_topology(device_uuid,version,policy_ts,policy_origin,peers) VALUES ('origin-a',5,1,'','[]')", []).unwrap();
    assert_ne!(counters, ChangeStamp::read(&conn).unwrap(), "a device that confirms a policy must be relayed too");
    assert_eq!(log, sync_store::max_log_seq(&conn).unwrap());
}

#[test]
fn authenticated_peer_errors_do_not_fall_back_to_other_addresses() {
    for message in [
        "peer error: a sync session with this device is already running",
        "certificate does not match the paired device",
        "sync batch could not be committed",
    ] {
        assert!(!super::manager::should_try_next_address(&anyhow::anyhow!(message)));
    }
}

#[test]
fn interrupted_transport_retries_but_protocol_errors_do_not() {
    use super::manager::should_try_next_address;
    for kind in [std::io::ErrorKind::UnexpectedEof, std::io::ErrorKind::ConnectionReset, std::io::ErrorKind::TimedOut] {
        let error = anyhow::Error::new(std::io::Error::new(kind, "connection interrupted")).context("sync failed");
        assert!(should_try_next_address(&error));
    }
    assert!(!should_try_next_address(&anyhow::anyhow!("peer sent oversized message")));
}

#[tokio::test]
async fn interrupted_sync_frame_is_a_retryable_transport_failure() {
    use tokio::io::AsyncWriteExt;
    let (mut reader, mut writer) = tokio::io::duplex(64);
    writer.write_all(&8_u32.to_be_bytes()).await.unwrap();
    writer.write_all(b"partial").await.unwrap();
    drop(writer);
    let error = super::protocol::read_message(&mut reader).await.unwrap_err();
    assert!(super::manager::should_try_next_address(&error));
}

#[test]
fn legacy_pairing_identity_does_not_require_a_listener_port() {
    let identity: super::pairing::IdentityExchange = serde_json::from_value(json!({
        "device_uuid": "peer", "device_name": "Device", "cert_der": [1, 2, 3]
    })).unwrap();
    assert_eq!(identity.sync_port, None);
    assert_eq!(identity.pairing_id, None);
}

#[test]
fn unpair_requires_the_current_pairing_identifier() {
    use super::manager::unpair_id_matches;
    let current = Some(Some("new-pairing".to_string()));
    assert!(unpair_id_matches(current.clone(), Some("new-pairing")));
    assert!(!unpair_id_matches(current.clone(), Some("old-pairing")));
    assert!(!unpair_id_matches(current, None));
    assert!(!unpair_id_matches(Some(None), None));
    assert!(unpair_id_matches(None, None));
}

#[test]
fn pairing_identifier_commits_and_rolls_back_with_peer_trust() {
    let db = test_db(&uuid("pairing-transaction"));
    let conn = db.lock().unwrap();
    sync_store::upsert_peer(&conn, "peer", "Original", "old-cert").unwrap();
    assert_eq!(sync_store::pairing_id(&conn, "peer").unwrap(), None);
    sync_store::set_pairing_id(&conn, "peer", Some("old-id")).unwrap();
    {
        let tx = conn.unchecked_transaction().unwrap();
        sync_store::upsert_peer(&tx, "peer", "Replacement", "new-cert").unwrap();
        sync_store::set_pairing_id(&tx, "peer", Some("new-id")).unwrap();
        tx.rollback().unwrap();
    }
    assert_eq!(sync_store::get_peer(&conn, "peer").unwrap().unwrap().cert_fp, "old-cert");
    assert_eq!(sync_store::pairing_id(&conn, "peer").unwrap(), Some(Some("old-id".into())));
    sync_store::remove_peer(&conn, "peer").unwrap();
    assert_eq!(sync_store::pairing_id(&conn, "peer").unwrap(), None);
}

#[tokio::test]
async fn approved_incoming_pairing_blocks_removal_and_another_pairing() {
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
    let pending = Arc::new(tokio::sync::Mutex::new(Some(())));
    let active = Arc::new(AtomicBool::new(false));
    {
        let mut guard = pending.lock().await;
        assert!(guard.take().is_some());
        active.store(true, Ordering::Release);
    }
    let mut attempts = Vec::new();
    for _ in 0..2 {
        let pending = pending.clone();
        let active = active.clone();
        attempts.push(tokio::spawn(async move {
            let guard = pending.lock().await;
            super::manager::pairing_busy(guard.is_some(), &active)
        }));
    }
    for attempt in attempts { assert!(attempt.await.unwrap()); }
    active.store(false, Ordering::Release);
    let guard = pending.lock().await;
    assert!(!super::manager::pairing_busy(guard.is_some(), &active));
}

#[test]
fn connection_details_validate_device_identity_and_tailscale_route() {
    use super::manager::parse_connection_details;
    let uuid = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    let (id, address) = parse_connection_details(&format!(" verenu-sync://{uuid}@100.64.0.1:50000 ")).unwrap();
    assert_eq!(id, uuid);
    assert_eq!(address.to_string(), "100.64.0.1:50000");
    for value in [
        format!("verenu-sync://{uuid}@127.0.0.1:50000"),
        format!("verenu-sync://{uuid}@100.64.0.1:0"),
        format!("verenu-sync://{uuid}@example.com:50000"),
        "verenu-sync://bad-id@100.64.0.1:50000".into(),
        format!("https://{uuid}@100.64.0.1:50000"),
    ] { assert!(parse_connection_details(&value).is_err(), "{value}"); }
}

#[test]
fn listener_port_is_stable_and_device_specific() {
    let first = super::manager::listener_port_for_uuid("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
    let repeated = super::manager::listener_port_for_uuid("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
    let second = super::manager::listener_port_for_uuid("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb");

    assert_eq!(first, repeated);
    assert_ne!(first, second);
    assert!((49_152..=u16::MAX).contains(&first));
    assert!((49_152..=u16::MAX).contains(&second));
}

#[test]
fn discovery_uses_advertised_tailscale_route_and_rejects_invalid_routes() {
    use super::manager::discovered_addresses;
    let lan: IpAddr = "192.0.2.10".parse().unwrap();
    let addresses = discovered_addresses([lan].into_iter(), Some("100.64.0.1"), 50000);
    assert_eq!(addresses, ["100.64.0.1:50000", "192.0.2.10:50000"]);
    for invalid in ["127.0.0.1", "192.0.2.1", "100.64.0.1:50000", "invalid"] {
        assert_eq!(
            discovered_addresses([lan].into_iter(), Some(invalid), 50000),
            ["192.0.2.10:50000"]
        );
    }
}

#[test]
fn routes_keep_fallbacks_in_order_without_duplicates() {
    let tailscale = "100.64.0.1:50000".parse().unwrap();
    let lan = "192.0.2.10:50000".parse().unwrap();
    assert_eq!(
        super::manager::unique_routes(vec![tailscale, lan, tailscale]),
        vec![tailscale, lan]
    );
}

#[test]
fn connection_candidates_try_stable_port_before_stale_advertisement() {
    let uuid = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
    let candidates =
        super::manager::connection_candidates(&["192.168.0.86:58546".to_string()], 58546, uuid);
    assert_eq!(candidates.len(), 2);
    assert_eq!(
        candidates[0].port(),
        super::manager::listener_port_for_uuid(uuid)
    );
    assert_eq!(candidates[1].port(), 58546);
}

#[test]
fn automatic_sync_has_exactly_one_initiator() {
    let a = "a734d68e-0000-0000-0000-000000000000";
    let b = "be256d68-0000-0000-0000-000000000000";
    assert!(super::manager::should_auto_initiate(a, b));
    assert!(!super::manager::should_auto_initiate(b, a));
}

#[test]
fn local_edits_sync_from_either_device_without_waiting_for_idle_interval() {
    use super::manager::automatic_session_due;
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let idle = Some((0, now + Duration::from_secs(30)));
    assert!(automatic_session_due("a", "b", true, false, idle, now));
    assert!(automatic_session_due("b", "a", true, false, idle, now));
    assert!(!automatic_session_due("b", "a", false, false, None, now));
    assert!(!automatic_session_due("a", "b", true, true, None, now));
    assert!(!automatic_session_due(
        "b",
        "a",
        true,
        false,
        Some((1, now + Duration::from_secs(3))),
        now
    ));
    assert!(automatic_session_due(
        "b",
        "a",
        true,
        false,
        Some((1, now)),
        now
    ));
}

#[test]
fn change_detection_covers_contexts_and_counters_without_compaction_churn() {
    let db = test_db(&uuid("aaaa"));
    let conn = db.lock().unwrap();
    let initial = super::manager::ChangeStamp::read(&conn).unwrap();
    conn.execute(
        "INSERT INTO contexts(name) VALUES('Synthetic automatic sync')",
        [],
    )
    .unwrap();
    let context = super::manager::ChangeStamp::read(&conn).unwrap();
    assert_ne!(initial, context);
    conn.execute("DELETE FROM sync_log", []).unwrap();
    assert_eq!(context, super::manager::ChangeStamp::read(&conn).unwrap());
    conn.execute(
        "INSERT OR REPLACE INTO lifetime_stats(id,total_words,dictionary_fixes) VALUES(1,7,2)",
        [],
    )
    .unwrap();
    assert_ne!(context, super::manager::ChangeStamp::read(&conn).unwrap());
}

#[test]
fn saved_routes_only_accept_tailscale_addresses() {
    use super::manager::parse_tailscale_address;
    assert_eq!(
        parse_tailscale_address("100.88.83.103:49522")
            .unwrap()
            .port(),
        49522
    );
    for value in [
        "127.0.0.1:80",
        "192.168.0.86:49522",
        "100.128.0.1:80",
        "100.64.0.1:0",
        "https://test.ts.net",
        "bad",
    ] {
        assert!(parse_tailscale_address(value).is_err(), "{value}");
    }
}

#[test]
fn a_device_only_tells_addresses_that_others_can_reach() {
    let told = |name, address: &str, p2p| super::manager::is_own_route(name, address.parse::<IpAddr>().unwrap(), p2p);
    assert!(told("wlan0", "192.168.0.187", false));
    assert!(told("tailscale0", "100.99.57.54", true));
    assert!(told("utun4", "100.99.57.54", true));
    // Phone networks use the same range as Tailscale, and nobody can reach a phone there.
    assert!(!told("rmnet_data2", "100.99.57.54", false));
    assert!(!told("pdp_ip0", "100.99.57.54", true));
    assert!(!told("docker0", "172.17.0.1", false));
    assert!(!told("lo", "127.0.0.1", false));
    assert!(!told("wlan0", "fd00::1", false));
}

#[test]
fn leaving_a_network_counts_as_moving_only_if_another_is_left() {
    let moved = |before: &[&str], now: &[&str]| {
        let set = |list: &[&str]| list.iter().map(|ip| ip.parse::<IpAddr>().unwrap()).collect();
        super::manager::has_moved(&set(before), &set(now))
    };
    let (own, home, away, six) = ("127.0.0.1", "192.168.0.7", "100.99.57.54", "2001:db8::1");
    assert!(moved(&[own, away], &[own, away, home]));
    assert!(moved(&[own, away, home], &[own, away]));
    assert!(!moved(&[own, home], &[own]));
    assert!(!moved(&[own, home, six], &[own, home]));
    assert!(!moved(&[own, home], &[own, home]));
    assert!(!moved(&[], &[own, home]));
}

#[test]
fn the_network_in_use_has_a_kind() {
    let kind = |address: &str| super::manager::route_kind(address.parse().unwrap());
    assert_eq!(kind("100.99.57.54:50000"), Some("tailscale"));
    assert_eq!(kind("192.168.0.187:50000"), Some("lan"));
    assert_eq!(kind("[::ffff:192.168.0.187]:50000"), Some("lan"));
    assert_eq!(kind("203.0.113.7:50000"), None);
}

#[test]
fn new_routes_push_out_the_oldest() {
    let route = |last: usize| std::net::SocketAddr::from(([192, 168, 0, last as u8], 50_000));
    let last = |saved: &[serde_json::Value]| saved.last().unwrap().as_str().unwrap().to_string();
    let mut saved = Vec::new();
    for index in 1..=20 { super::manager::add_routes(&mut saved, &[route(index)], true); }
    assert_eq!(saved.len(), 12);
    assert_eq!(last(&saved), route(20).to_string());
    // Told again, a known one counts as new. One that was only tried does not.
    super::manager::add_routes(&mut saved, &[route(15)], false);
    assert_eq!(last(&saved), route(20).to_string());
    super::manager::add_routes(&mut saved, &[route(15), route(16)], true);
    assert_eq!((saved.len(), last(&saved)), (12, route(15).to_string()));
}

#[test]
fn discovery_excludes_tunnels_virtual_and_non_lan_interfaces() {
    assert!(!super::manager::is_discovery_interface_allowed(
        "Tailscale",
        "100.99.57.54".parse::<IpAddr>().unwrap(),
        true,
    ));
    assert!(!super::manager::is_discovery_interface_allowed(
        "Ethernet",
        "100.99.57.54".parse::<IpAddr>().unwrap(),
        false,
    ));
    assert!(!super::manager::is_discovery_interface_allowed(
        "vEthernet (Default Switch)",
        "172.20.0.1".parse::<IpAddr>().unwrap(),
        false,
    ));
    assert!(!super::manager::is_discovery_interface_allowed(
        "Ethernet",
        "169.254.61.34".parse::<IpAddr>().unwrap(),
        false,
    ));
    assert!(super::manager::is_discovery_interface_allowed(
        "Ethernet 2",
        "192.168.0.187".parse::<IpAddr>().unwrap(),
        false,
    ));
}

pub(super) fn test_db(device_uuid: &str) -> DbHandle {
    crate::legal_consent::enable_test_consent();
    let conn = db::open(":memory:").expect("test db");
    {
        let guard = conn.lock().expect("lock");
        sync_store::ensure_self_identity(&guard, device_uuid, "Test Device").expect("identity");
    }
    conn
}

fn uuid(prefix: &str) -> String {
    format!(
        "{prefix}-{}",
        crate::sync::identity::fingerprint_of(prefix.as_bytes())
            .get(..8)
            .expect("len")
    )
}

fn row_uuid(conn: &rusqlite::Connection, table: &str, id: i64) -> String {
    conn.query_row(
        &format!("SELECT uuid FROM {table} WHERE id = ?1"),
        rusqlite::params![id],
        |r| r.get(0),
    )
    .expect("row uuid")
}

pub(super) fn count(conn: &rusqlite::Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).expect("count")
}

fn exchange(a: &DbHandle, b: &DbHandle) {
    for _ in 0..2 {
        for (from, to) in [(a, b), (b, a)] {
            let ops = {
                let conn = from.lock().expect("lock");
                let mut progress = engine::SnapshotProgress::default();
                let (ops, _cursor, _done) =
                    engine::collect_ops(&conn, 0, false, 10_000, &mut progress).expect("collect");
                ops
            };
            let summary = {
                let conn = to.lock().expect("lock");
                engine::apply_ops(&conn, &ops).expect("apply")
            };
            let _ = summary;
        }
    }
}

pub(super) struct TestHost {
    uuid: String,
    version: String,
    data_versions: (u32, u32),
    badges: Option<std::sync::Arc<super::badges::Badges>>,
    refused_setting: Option<String>,
    db_probe: Option<DbHandle>,
    quota: Option<super::limits::Quota>,
    pub(super) settings: std::sync::Mutex<std::collections::HashMap<String, serde_json::Value>>,
    pub(super) stamps: std::sync::Mutex<std::collections::HashMap<String, (i64, String)>>,
    pub(super) contributions: std::sync::Mutex<Option<serde_json::Value>>,
    pub(super) answers: std::sync::Mutex<serde_json::Value>,
    /// Everything other devices said, as text.
    pub(super) received: std::sync::Mutex<Vec<String>>,
    setting_batch_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    fail_setting_batch: bool,
}

impl TestHost {
    pub(super) fn new(uuid: &str) -> Self {
        Self {
            uuid: uuid.to_string(),
            version: "test".to_string(),
            data_versions: (super::compat::DATA_VERSION, super::compat::OLDEST_DATA_VERSION),
            badges: None,
            refused_setting: None,
            db_probe: None,
            quota: None,
            settings: Default::default(),
            stamps: Default::default(),
            contributions: Default::default(),
            answers: Default::default(),
            received: Default::default(),
            setting_batch_calls: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            fail_setting_batch: false,
        }
    }

    pub(super) fn set_badges(&mut self, badges: std::sync::Arc<super::badges::Badges>) { self.badges = Some(badges); }
    pub(super) fn clear_badges(&mut self) { self.badges = None; }
    pub(super) fn set_data_versions(&mut self, versions: (u32, u32)) { self.data_versions = versions; }

    pub(super) fn github_username(&self) -> String {
        self.settings.lock().unwrap().get(crate::data::store::GITHUB_USERNAME).and_then(|name| name.as_str().map(str::to_owned)).unwrap_or_default()
    }

    pub(super) fn set_github_username(&self, name: &str, stamp: (i64, &str)) {
        self.settings.lock().unwrap().insert(crate::data::store::GITHUB_USERNAME.into(), name.into());
        self.stamps.lock().unwrap().insert(crate::data::store::GITHUB_USERNAME.into(), (stamp.0, stamp.1.into()));
    }

    fn with_db_probe(mut self, db: &DbHandle) -> Self {
        self.db_probe = Some(db.clone());
        self
    }

    fn with_failing_setting_batch(mut self) -> Self {
        self.fail_setting_batch = true;
        self
    }
}

impl SyncHost for TestHost {
    fn device_uuid(&self) -> String {
        self.uuid.clone()
    }

    fn device_name(&self) -> String {
        "Test".to_string()
    }

    fn app_version(&self) -> String {
        self.version.clone()
    }

    fn data_versions(&self) -> (u32, u32) {
        self.data_versions
    }

    fn badges(&self) -> Option<std::sync::Arc<super::badges::Badges>> { self.badges.clone() }

    fn news(&self) -> Vec<(String, serde_json::Value)> {
        let contributions = self.contributions.lock().unwrap().clone().and_then(|cache| crate::commands::github::told(cache, &self.github_username()));
        crate::api::update_answers::told(&self.answers.lock().unwrap()).into_iter().chain(contributions.map(|value| ("github".into(), value))).collect()
    }

    fn hear_news(&self, key: &str, value: &serde_json::Value) {
        self.received.lock().unwrap().push(format!("{key} {value}"));
        if key == "github" {
            let mut cache = self.contributions.lock().unwrap();
            if let Some(new) = crate::commands::github::heard(cache.clone(), &self.github_username(), value, &crate::commands::github::Here::read()) { *cache = Some(new); }
            return;
        }
        let mut answers = self.answers.lock().unwrap();
        if let Some(new) = crate::api::update_answers::heard(answers.clone(), key, value, chrono::Utc::now().timestamp()) { *answers = new; }
    }

    fn pace(&self, _peer: &str, kind: super::limits::Kind) -> Option<tokio::time::Instant> { self.quota.as_ref()?.spend(kind) }

    fn check_setting(&self, key: &str, _value: &serde_json::Value) -> Result<(), String> {
        if self.refused_setting.as_deref() == Some(key) { return Err("unknown choice".into()); }
        Ok(())
    }

    fn settings_payload(&self) -> Result<Vec<super::protocol::SettingRecord>> {
        if let Some(db) = &self.db_probe {
            let conn = db.lock().expect("settings payload database lock");
            let _: i64 = conn.query_row("SELECT 1", [], |row| row.get(0))?;
        }
        let settings = self.settings.lock().expect("settings");
        let stamps = self.stamps.lock().expect("stamps");
        Ok(settings
            .iter()
            .map(|(key, value)| super::protocol::SettingRecord {
                key: key.clone(),
                value: value.clone(),
                ts_ms: stamps.get(key).map(|s| s.0).unwrap_or(0),
                origin: stamps.get(key).map(|s| s.1.clone()).unwrap_or_default(),
            })
            .collect())
    }

    fn apply_remote_setting(&self, key: &str, value: &serde_json::Value) -> Result<(), String> {
        self.settings
            .lock()
            .expect("settings")
            .insert(key.to_string(), value.clone());
        Ok(())
    }

    fn apply_remote_settings(
        &self,
        settings: &[(String, serde_json::Value)],
    ) -> Result<(), String> {
        self.setting_batch_calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if self.fail_setting_batch {
            return Err("simulated settings persistence failure".to_string());
        }
        let mut values = self.settings.lock().expect("settings");
        for (key, value) in settings {
            self.received.lock().unwrap().push(format!("{key} {value}"));
            values.insert(key.clone(), value.clone());
        }
        Ok(())
    }
}

fn peer_of(device_uuid: &str) -> sync_store::SyncPeer {
    sync_store::SyncPeer {
        device_uuid: device_uuid.to_string(),
        name: "Peer".to_string(),
        cert_fp: String::new(),
        added_at: String::new(),
        last_sync_at: None,
        send_cursor: 0,
        needs_snapshot: true,
        last_error: None,
        refuses_mute: false,
    }
}

#[test]
fn triggers_capture_content_changes() {
    let a_uuid = uuid("aaaa");
    let db = test_db(&a_uuid);
    let dict =
        db::insert_dictionary_entry_returning(&db, "Groq", Some("Grock"), None).expect("insert");
    let snippet =
        db::insert_snippet_returning(&db, "addr", "123 Main St", "", None).expect("snippet");
    let context =
        db::insert_context_returning(&db, "Work", None, None, None, None, false).expect("context");
    db::assign_context_target(&db, context.id, "code.exe").expect("target");

    let conn = db.lock().expect("lock");
    let log_count = count(&conn, "SELECT COUNT(*) FROM sync_log");
    assert!(log_count >= 4, "expected >= 4 log entries, got {log_count}");
    let dict_uuid = row_uuid(&conn, "dictionary", dict.id);
    let stamped = sync_store::latest_op_stamp(&conn, "dictionary", &dict_uuid)
        .expect("stamp")
        .expect("stamp exists");
    assert_eq!(stamped.1, a_uuid, "origin should be this device");
    let snippet_uuid = row_uuid(&conn, "snippets", snippet.id);
    assert!(
        uuid::Uuid::parse_str(&dict_uuid).is_ok(),
        "trigger-generated dictionary UUID should be canonical"
    );
    assert!(
        uuid::Uuid::parse_str(&snippet_uuid).is_ok(),
        "trigger-generated snippet UUID should be canonical"
    );
    assert!(
        sync_store::latest_op_stamp(&conn, "snippets", &snippet_uuid)
            .expect("stamp")
            .is_some(),
        "snippet change captured"
    );
}

#[test]
fn engine_applied_ops_are_not_recaptured() {
    let db = test_db(&uuid("bbbb"));
    let op = test_dictionary_op("term-a", 100);
    {
        let conn = db.lock().expect("lock");
        engine::apply_ops(&conn, std::slice::from_ref(&op)).expect("apply");
    }
    let conn = db.lock().expect("lock");
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM sync_log"), 1);
    let stamp = sync_store::latest_op_stamp(&conn, "dictionary", &op.row_uuid)
        .expect("stamp")
        .expect("stamp");
    assert_eq!(stamp.0, 100, "remote stamp must be preserved");
}

#[test]
fn apply_batch_preserves_equal_rank_order_and_counts_skips() {
    let db = test_db(&uuid("ordered-batch"));
    let first = test_dictionary_op("first-payload", 100);
    let mut duplicate = first.clone();
    duplicate.payload.as_mut().unwrap()["term"] = json!("second-payload");
    let mut unknown = first.clone();
    unknown.table = "unknown-table".into();
    let ops = vec![first, duplicate, unknown];
    let before = serde_json::to_value(&ops).unwrap();
    let conn = db.lock().unwrap();
    let summary = engine::apply_ops(&conn, &ops).unwrap();
    assert_eq!((summary.applied, summary.skipped), (1, 2));
    assert!(summary.dictionary);
    assert!(!summary.contexts && !summary.history && !summary.deferred);
    let term: String = conn
        .query_row("SELECT term FROM dictionary", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        term, "first-payload",
        "equal-rank operations retain input order"
    );
    assert_eq!(
        serde_json::to_value(&ops).unwrap(), before,
        "deserialization preserves borrowed payloads"
    );
}

fn test_dictionary_op(term: &str, ts_ms: i64) -> super::protocol::SyncOp {
    super::protocol::SyncOp {
        table: "dictionary".to_string(),
        row_uuid: uuid(term),
        op: "upsert".to_string(),
        ts_ms,
        origin: uuid("origin"),
        origin_seq: ts_ms,
        payload: Some(json!({
            "term": term,
            "mistake": null,
            "auto_learned": false,
            "correction_count": 0,
            "confidence_tier": "manual",
            "last_seen_at": null,
            "created_at": "2026-01-01 00:00:00",
        })),
    }
}

#[test]
fn dictionary_confidence_syncs_and_old_payload_preserves_it() {
    let db = test_db(&uuid("confidence-sync"));
    let mut op = test_dictionary_op("SyntheticTerm", 100);
    op.payload.as_mut().unwrap()["replacement_confidence"] = json!("high");
    let conn = db.lock().unwrap();
    engine::apply_ops(&conn, &[op.clone()]).unwrap();
    op.ts_ms = 200;
    op.origin_seq = 200;
    op.payload.as_mut().unwrap().as_object_mut().unwrap().remove("replacement_confidence");
    engine::apply_ops(&conn, &[op]).unwrap();
    let confidence: String = conn.query_row("SELECT replacement_confidence FROM dictionary WHERE term='SyntheticTerm'", [], |r| r.get(0)).unwrap();
    assert_eq!(confidence, "high");
}

fn correction_row_uuid(conn: &rusqlite::Connection, context_id: i64, dictionary_id: i64) -> String {
    conn.query_row(
        "SELECT uuid FROM dictionary_corrections
          WHERE context_id = ?1 AND dictionary_id = ?2
          ORDER BY id LIMIT 1",
        rusqlite::params![context_id, dictionary_id],
        |r| r.get(0),
    )
    .expect("correction uuid")
}

fn context_uuid(conn: &rusqlite::Connection, context_id: i64) -> String {
    conn.query_row(
        "SELECT uuid FROM contexts WHERE id = ?1",
        rusqlite::params![context_id],
        |r| r.get(0),
    )
    .expect("context uuid")
}

fn dictionary_op_with_uuid(row_uuid: &str, term: &str, ts_ms: i64) -> super::protocol::SyncOp {
    super::protocol::SyncOp {
        table: "dictionary".to_string(),
        row_uuid: row_uuid.to_string(),
        op: "upsert".to_string(),
        ts_ms,
        origin: uuid("remote-dictionary"),
        origin_seq: ts_ms,
        payload: Some(json!({
            "term": term,
            "mistake": null,
            "auto_learned": false,
            "correction_count": 0,
            "confidence_tier": "manual",
            "last_seen_at": null,
            "created_at": "2026-01-01 00:00:00",
        })),
    }
}

fn dictionary_correction_op(
    row_uuid: &str,
    context_uuid: &str,
    dictionary_uuid: &str,
    dictionary_term: &str,
    mistake: &str,
    ts_ms: i64,
) -> super::protocol::SyncOp {
    super::protocol::SyncOp {
        table: "dictionary_corrections".to_string(),
        row_uuid: row_uuid.to_string(),
        op: "upsert".to_string(),
        ts_ms,
        origin: uuid("remote-correction"),
        origin_seq: ts_ms,
        payload: Some(json!({
            "context_uuid": context_uuid,
            "dictionary_uuid": dictionary_uuid,
            "dictionary_term": dictionary_term,
            "mistake": mistake,
            "auto_learned": true,
            "correction_count": 1,
            "confidence_tier": "high",
            "last_seen_at": null,
            "created_at": "2026-01-01 00:00:00",
        })),
    }
}

#[test]
fn context_correction_delta_roundtrip_preserves_scope_and_identity() {
    let a = test_db(&uuid("correction-a"));
    let b = test_db(&uuid("correction-b"));
    let context = db::insert_context_returning(&a, "Development", None, None, None, None, false)
        .expect("context");
    let entry = db::insert_dictionary_entry_returning(
        &a,
        "Kubernetes",
        Some("Koobernetes"),
        Some(context.id),
    )
    .expect("dictionary entry");
    let (source_context_uuid, source_correction_uuid) = {
        let conn = a.lock().expect("lock");
        (
            context_uuid(&conn, context.id),
            correction_row_uuid(&conn, context.id, entry.id),
        )
    };

    exchange(&a, &b);

    let conn = b.lock().expect("lock");
    let target_context_id: i64 = conn
        .query_row(
            "SELECT id FROM contexts WHERE uuid = ?1",
            rusqlite::params![source_context_uuid],
            |r| r.get(0),
        )
        .expect("synced context");
    let targeted_mapping_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM dictionary_corrections WHERE context_id = ?1",
            rusqlite::params![target_context_id],
            |r| r.get(0),
        )
        .expect("targeted mapping count");
    assert_eq!(targeted_mapping_count, 1);
    let mapping: (String, String, String, i64) = conn
        .query_row(
            "SELECT c.uuid, d.term, c.mistake, c.auto_learned
               FROM dictionary_corrections c
               INNER JOIN dictionary d ON d.id = c.dictionary_id
              WHERE c.context_id = ?1",
            rusqlite::params![target_context_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("synced correction");
    assert_eq!(mapping.0, source_correction_uuid);
    assert_eq!(mapping.1, "Kubernetes");
    assert_eq!(mapping.2, "Koobernetes");
    assert_eq!(mapping.3, 0, "manual mapping stays manual over sync");
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM dictionary_corrections
              WHERE context_id = (SELECT id FROM contexts WHERE is_everywhere = 1)"
        ),
        0,
        "a targeted correction must not be copied to Everywhere"
    );
}

#[test]
fn correction_snapshot_is_dependency_ordered_and_refreshes_dictionary() {
    let a = test_db(&uuid("correction-snapshot-a"));
    let b = test_db(&uuid("correction-snapshot-b"));
    let context = db::insert_context_returning(&a, "Writing", None, None, None, None, false)
        .expect("context");
    let entry = db::insert_dictionary_entry_returning(
        &a,
        "PostgreSQL",
        Some("PostgresQL"),
        Some(context.id),
    )
    .expect("dictionary entry");
    let conn_a = a.lock().expect("lock");
    let mut progress = engine::SnapshotProgress::default();
    let (ops, cursor, done) =
        engine::collect_ops(&conn_a, 0, true, 10_000, &mut progress).expect("snapshot");
    assert!(done);
    assert!(cursor > 0);
    let correction_index = ops
        .iter()
        .position(|op| op.table == "dictionary_corrections")
        .expect("correction snapshot op");
    let dictionary_index = ops
        .iter()
        .position(|op| op.table == "dictionary")
        .expect("dictionary snapshot op");
    let context_index = ops
        .iter()
        .position(|op| op.table == "contexts" && op.row_uuid == context_uuid(&conn_a, context.id))
        .expect("context snapshot op");
    assert!(dictionary_index < correction_index);
    assert!(context_index < correction_index);
    drop(conn_a);

    let summary = {
        let conn_b = b.lock().expect("lock");
        engine::apply_ops(&conn_b, &ops).expect("apply snapshot")
    };
    assert!(summary.dictionary);
    assert!(summary.dictionary_corrections);
    assert!(summary.touched_tables().contains(&"dictionary_corrections"));
    let conn_b = b.lock().expect("lock");
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM dictionary"), 1);
    assert_eq!(
        count(&conn_b, "SELECT COUNT(*) FROM dictionary_corrections"),
        1
    );
    assert_eq!(
        count(&conn_b, "SELECT COUNT(*) FROM dictionary_contexts"),
        1
    );
    let _ = entry;
}

#[test]
fn correction_apply_waits_for_both_parents_even_when_batch_is_reversed() {
    let db = test_db(&uuid("correction-dependencies"));
    let context_name = "Scoped Context";
    let context_uuid = uuid(context_name);
    let dictionary_uuid = uuid("scoped-canonical");
    let correction_uuid = uuid("scoped-correction");
    let context_op = test_context_op(context_name, 100, "editor.exe", None);
    let dictionary_op = dictionary_op_with_uuid(&dictionary_uuid, "ScopedTerm", 101);
    let correction_op = dictionary_correction_op(
        &correction_uuid,
        &context_uuid,
        &dictionary_uuid,
        "ScopedTerm",
        "ScopedMistake",
        102,
    );

    let summary = {
        let conn = db.lock().expect("lock");
        engine::apply_ops(&conn, &[correction_op, context_op, dictionary_op])
            .expect("apply reversed dependency batch")
    };
    assert_eq!(summary.applied, 3);
    let conn = db.lock().expect("lock");
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM dictionary"), 1);
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM dictionary_corrections"),
        1
    );
    let stored: (String, String) = conn
        .query_row(
            "SELECT d.term, c.mistake
               FROM dictionary_corrections c
               INNER JOIN dictionary d ON d.id = c.dictionary_id",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("stored correction");
    assert_eq!(
        stored,
        ("ScopedTerm".to_string(), "ScopedMistake".to_string())
    );
}

#[test]
fn correction_dependency_is_retried_when_parent_arrives_in_a_later_batch() {
    let db = test_db(&uuid("correction-deferred"));
    let context =
        db::insert_context_returning(&db, "Deferred Context", None, None, None, None, false)
            .expect("context");
    let conn = db.lock().expect("lock");
    let context_uuid = context_uuid(&conn, context.id);
    let dictionary_uuid = uuid("deferred-canonical");
    let correction_uuid = uuid("deferred-correction");
    let correction = dictionary_correction_op(
        &correction_uuid,
        &context_uuid,
        &dictionary_uuid,
        "DeferredTerm",
        "DeferredMistake",
        200,
    );

    let first = engine::apply_ops(&conn, std::slice::from_ref(&correction)).expect("defer correction");
    assert!(first.deferred);
    assert_eq!(first.applied, 0);
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM dictionary_corrections"),
        0
    );

    let dictionary = dictionary_op_with_uuid(&dictionary_uuid, "DeferredTerm", 201);
    let second = engine::apply_ops(&conn, &[dictionary, correction]).expect("retry correction");
    assert!(!second.deferred);
    assert_eq!(second.applied, 2);
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM dictionary_corrections"),
        1
    );
}

#[test]
fn stale_correction_cannot_restore_removed_context_membership() {
    let db = test_db(&uuid("correction-membership-tombstone"));
    let context =
        db::insert_context_returning(&db, "Removed Mapping", None, None, None, None, false)
            .expect("context");
    let entry = db::insert_dictionary_entry_returning(
        &db,
        "MembershipTerm",
        Some("MembershipMistake"),
        Some(context.id),
    )
    .expect("entry");
    let conn = db.lock().expect("lock");
    let context_uuid = context_uuid(&conn, context.id);
    let dictionary_uuid = row_uuid(&conn, "dictionary", entry.id);
    let correction_uuid = correction_row_uuid(&conn, context.id, entry.id);

    let mut progress = engine::SnapshotProgress::default();
    let (mut context_ops, _, _) =
        engine::collect_ops(&conn, 0, true, 10_000, &mut progress).expect("context snapshot");
    let context_op = context_ops
        .iter_mut()
        .find(|op| op.table == "contexts" && op.row_uuid == context_uuid)
        .expect("context aggregate")
        .clone();
    let mut context_op = context_op;
    context_op.ts_ms = sync_store::now_ms() + 10_000;
    context_op.origin = uuid("membership-removal");
    context_op.origin_seq = 1;
    let payload = context_op.payload.as_mut().expect("context payload");
    payload["dictionary_uuids"] = json!([]);
    payload["dictionary_entries"] = json!([]);
    let mut membership_remove = context_ops.iter().find(|op| op.table == "vocabulary_membership_dots"
        && op.payload.as_ref().is_some_and(|row| row["dictionary_uuid"] == dictionary_uuid)).expect("membership dot").clone();
    membership_remove.payload.as_mut().unwrap()["removed"] = json!(true);
    membership_remove.ts_ms = context_op.ts_ms;

    let stale = dictionary_correction_op(
        &correction_uuid,
        &context_uuid,
        &dictionary_uuid,
        "MembershipTerm",
        "MembershipMistake",
        1,
    );
    let summary = engine::apply_ops(&conn, &[stale, context_op, membership_remove]).expect("remove membership");
    assert!(summary.contexts);
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM dictionary_corrections"),
        0
    );
    let assigned: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM dictionary_contexts WHERE context_id = ?1",
            rusqlite::params![context.id],
            |r| r.get(0),
        )
        .expect("membership count");
    assert_eq!(assigned, 0);

    let mut skewed_stale = dictionary_correction_op(
        &correction_uuid, &context_uuid, &dictionary_uuid, "MembershipTerm", "MembershipMistake", 1,
    );
    skewed_stale.ts_ms = sync_store::now_ms() + 60_000;
    engine::apply_ops(&conn, &[skewed_stale]).expect("replay stale correction with skewed clock");
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM dictionary_corrections"), 0);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM dictionary_contexts"), 0);
}

#[test]
fn correction_does_not_fallback_after_canonical_delete_tombstone() {
    let db = test_db(&uuid("correction-deleted-parent"));
    let context =
        db::insert_context_returning(&db, "Deleted Parent", None, None, None, None, false)
            .expect("context");
    let old =
        db::insert_dictionary_entry_returning(&db, "DeletedCanonical", None, Some(context.id))
            .expect("old canonical");
    let conn = db.lock().expect("lock");
    let context_uuid = context_uuid(&conn, context.id);
    let old_dictionary_uuid = row_uuid(&conn, "dictionary", old.id);
    let delete = super::protocol::SyncOp {
        table: "dictionary".to_string(),
        row_uuid: old_dictionary_uuid.clone(),
        op: "delete".to_string(),
        ts_ms: sync_store::now_ms() + 10_000,
        origin: uuid("canonical-delete"),
        origin_seq: 1,
        payload: None,
    };
    engine::apply_ops(&conn, &[delete]).expect("delete canonical");
    drop(conn);
    let replacement =
        db::insert_dictionary_entry_returning(&db, "DeletedCanonical", None, Some(context.id))
            .expect("replacement canonical");
    let conn = db.lock().expect("lock");
    let replacement_uuid = row_uuid(&conn, "dictionary", replacement.id);
    assert_ne!(old_dictionary_uuid, replacement_uuid);

    let stale = dictionary_correction_op(
        &uuid("stale-deleted-correction"),
        &context_uuid,
        &old_dictionary_uuid,
        "DeletedCanonical",
        "StaleMistake",
        sync_store::now_ms() + 20_000,
    );
    let summary = engine::apply_ops(&conn, &[stale]).expect("ignore deleted-parent child");
    assert_eq!(summary.applied, 0);
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM dictionary_corrections"),
        0
    );
}

#[test]
fn context_membership_follows_local_canonical_natural_key_winner() {
    let db = test_db(&uuid("local-canonical-winner"));
    let context =
        db::insert_context_returning(&db, "Natural Key Context", None, None, None, None, false)
            .expect("context");
    let local = db::insert_dictionary_entry_returning(&db, "NaturalTerm", None, Some(context.id))
        .expect("local canonical");
    let conn = db.lock().expect("lock");
    let context_uuid = context_uuid(&conn, context.id);
    let remote_dictionary_uuid = uuid("losing-remote-canonical");
    let remote_dictionary = dictionary_op_with_uuid(&remote_dictionary_uuid, "NaturalTerm", 1);
    engine::apply_ops(&conn, &[remote_dictionary]).expect("keep local canonical");
    let local_dictionary_uuid = row_uuid(&conn, "dictionary", local.id);
    assert_ne!(local_dictionary_uuid, remote_dictionary_uuid);

    let context_op = super::protocol::SyncOp {
        table: "contexts".to_string(),
        row_uuid: context_uuid.clone(),
        op: "upsert".to_string(),
        ts_ms: sync_store::now_ms() + 20_000,
        origin: uuid("remote-context-membership"),
        origin_seq: 1,
        payload: Some(json!({
            "name": "Natural Key Context",
            "is_everywhere": false,
            "icon": null,
            "tone": null,
            "cleanup_intensity": null,
            "color": null,
            "custom_instructions": null,
            "contextual_formatting_disabled": false,
            "pinned_at": null,
            "created_at": "2026-01-01 00:00:00",
            "updated_at": "2026-01-01 00:00:00",
            "targets": [],
            "websites": [],
            "dictionary_uuids": [remote_dictionary_uuid],
            "dictionary_entries": [{"uuid": remote_dictionary_uuid, "term": "NaturalTerm"}],
            "snippet_uuids": [],
        })),
    };
    engine::apply_ops(&conn, &[context_op]).expect("resolve membership natural key");
    let assigned: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM dictionary_contexts WHERE context_id = ?1 AND dictionary_id = ?2",
            rusqlite::params![context.id, local.id],
            |r| r.get(0),
        )
        .expect("membership count");
    assert_eq!(assigned, 1);
}

#[test]
fn correction_follows_natural_key_loser_tombstone() {
    let db = test_db(&uuid("natural-key-child-follow"));
    let context =
        db::insert_context_returning(&db, "Natural Child Context", None, None, None, None, false)
            .expect("context");
    let local =
        db::insert_dictionary_entry_returning(&db, "NaturalChildTerm", None, Some(context.id))
            .expect("local canonical");
    let conn = db.lock().expect("lock");
    let context_uuid = context_uuid(&conn, context.id);
    let remote_dictionary_uuid = uuid("natural-child-loser");
    engine::apply_ops(
        &conn,
        &[dictionary_op_with_uuid(
            &remote_dictionary_uuid,
            "NaturalChildTerm",
            1,
        )],
    )
    .expect("record natural-key loser");
    let correction = dictionary_correction_op(
        &uuid("natural-child-correction"),
        &context_uuid,
        &remote_dictionary_uuid,
        "NaturalChildTerm",
        "NaturalChildMistake",
        sync_store::now_ms() + 1,
    );
    let summary = engine::apply_ops(&conn, &[correction]).expect("follow natural-key loser");
    assert_eq!(summary.applied, 1);
    let stored_dictionary_id: i64 = conn
        .query_row(
            "SELECT dictionary_id FROM dictionary_corrections WHERE context_id = ?1",
            rusqlite::params![context.id],
            |r| r.get(0),
        )
        .expect("mapping dictionary id");
    assert_eq!(stored_dictionary_id, local.id);
}

#[test]
fn dictionary_natural_key_winner_reparents_child_corrections() {
    let db = test_db(&uuid("reparent-target"));
    let context = db::insert_context_returning(&db, "Development", None, None, None, None, false)
        .expect("context");
    let local = db::insert_dictionary_entry_returning(
        &db,
        "SharedTerm",
        Some("SharedMistake"),
        Some(context.id),
    )
    .expect("local dictionary entry");
    let conn = db.lock().expect("lock");
    let local_correction_uuid = correction_row_uuid(&conn, context.id, local.id);
    let remote_uuid = uuid("remote-shared-term");
    let remote = dictionary_op_with_uuid(&remote_uuid, "SharedTerm", sync_store::now_ms() + 10_000);
    let summary = engine::apply_ops(&conn, &[remote]).expect("apply remote winner");
    assert_eq!(summary.applied, 1);
    let (dictionary_id, stored_uuid): (i64, String) = conn
        .query_row(
            "SELECT id, uuid FROM dictionary WHERE term = 'SharedTerm'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("winning dictionary row");
    assert_eq!(stored_uuid, remote_uuid);
    let mapping: (String, String) = conn
        .query_row(
            "SELECT c.uuid, c.mistake FROM dictionary_corrections c
              WHERE c.context_id = ?1 AND c.dictionary_id = ?2",
            rusqlite::params![context.id, dictionary_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("reparented correction");
    assert_eq!(mapping.0, local_correction_uuid);
    assert_eq!(mapping.1, "SharedMistake");
}

#[test]
fn correction_delta_falls_back_to_canonical_term_after_uuid_conflict() {
    let db = test_db(&uuid("correction-natural-key"));
    let context = db::insert_context_returning(&db, "Development", None, None, None, None, false)
        .expect("context");
    let entry = db::insert_dictionary_entry_returning(&db, "SharedTerm", None, Some(context.id))
        .expect("canonical entry");
    let conn = db.lock().expect("lock");
    let context_uuid = context_uuid(&conn, context.id);
    let local_dictionary_uuid = row_uuid(&conn, "dictionary", entry.id);
    let remote_dictionary_uuid = uuid("losing-canonical");
    let correction = dictionary_correction_op(
        &uuid("in-flight-correction"),
        &context_uuid,
        &remote_dictionary_uuid,
        "SharedTerm",
        "DifferentMistake",
        sync_store::now_ms() + 10_000,
    );
    assert_ne!(local_dictionary_uuid, remote_dictionary_uuid);
    let summary = engine::apply_ops(&conn, &[correction]).expect("apply natural-key fallback");
    assert_eq!(summary.applied, 1);
    let stored: (String, String) = conn
        .query_row(
            "SELECT d.uuid, c.mistake
               FROM dictionary_corrections c
               INNER JOIN dictionary d ON d.id = c.dictionary_id
              WHERE c.context_id = ?1",
            rusqlite::params![context.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("fallback correction");
    assert_eq!(stored.0, local_dictionary_uuid);
    assert_eq!(stored.1, "DifferentMistake");
}

#[test]
fn rejected_remote_auto_correction_gets_a_tombstone() {
    let db = test_db(&uuid("manual-correction-wins"));
    let context = db::insert_context_returning(&db, "Development", None, None, None, None, false)
        .expect("context");
    let entry = db::insert_dictionary_entry_returning(
        &db,
        "SharedTerm",
        Some("SharedMistake"),
        Some(context.id),
    )
    .expect("manual correction");
    let conn = db.lock().expect("lock");
    let context_uuid = context_uuid(&conn, context.id);
    let dictionary_uuid = row_uuid(&conn, "dictionary", entry.id);
    let remote_uuid = uuid("rejected-auto-correction");
    let summary = engine::apply_ops(
        &conn,
        &[dictionary_correction_op(
            &remote_uuid,
            &context_uuid,
            &dictionary_uuid,
            "SharedTerm",
            "SharedMistake",
            sync_store::now_ms() + 10_000,
        )],
    )
    .expect("apply rejected correction");

    assert_eq!(summary.applied, 0);
    let retained_manual: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM dictionary_corrections
              WHERE context_id = ?1 AND mistake = 'SharedMistake' AND auto_learned = 0",
            rusqlite::params![context.id],
            |r| r.get(0),
        )
        .expect("retained manual correction");
    assert_eq!(retained_manual, 1);
    let tombstone: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_log
              WHERE table_name = 'dictionary_corrections'
                AND row_uuid = ?1 AND op = 'delete'",
            rusqlite::params![remote_uuid],
            |r| r.get(0),
        )
        .expect("rejected correction tombstone");
    assert_eq!(tombstone, 1);
}

#[test]
fn natural_key_tombstone_does_not_drop_children_before_winner_arrives() {
    let db = test_db(&uuid("natural-tombstone-children"));
    let context = db::insert_context_returning(&db, "Development", None, None, None, None, false)
        .expect("context");
    let local = db::insert_dictionary_entry_returning(
        &db,
        "SharedTerm",
        Some("SharedMistake"),
        Some(context.id),
    )
    .expect("local canonical");
    let conn = db.lock().expect("lock");
    let context_id_uuid = context_uuid(&conn, context.id);
    let local_uuid = row_uuid(&conn, "dictionary", local.id);
    let tombstone = super::protocol::SyncOp {
        table: "dictionary_natural_key".to_string(),
        row_uuid: local_uuid.clone(),
        op: "delete".to_string(),
        ts_ms: sync_store::now_ms() + 10_000,
        origin: uuid("natural-tombstone-origin"),
        origin_seq: 1,
        payload: None,
    };
    engine::apply_ops(&conn, &[tombstone]).expect("apply natural-key tombstone");
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM dictionary"), 1);
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM dictionary_corrections"),
        1
    );

    let winner = dictionary_op_with_uuid(
        &uuid("natural-tombstone-winner"),
        "SharedTerm",
        sync_store::now_ms() + 20_000,
    );
    engine::apply_ops(&conn, &[winner]).expect("apply canonical winner");
    let stored: (String, String) = conn
        .query_row(
            "SELECT d.uuid, c.mistake
               FROM dictionary_corrections c
               INNER JOIN dictionary d ON d.id = c.dictionary_id",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("reparented correction");
    assert_ne!(stored.0, local_uuid);
    assert_eq!(stored.1, "SharedMistake");
    assert_eq!(context_uuid(&conn, context.id), context_id_uuid);
}

#[test]
fn correction_delete_is_scoped_and_leaves_canonical_dictionary_row() {
    let db = test_db(&uuid("correction-delete"));
    let context =
        db::insert_context_returning(&db, "Work", None, None, None, None, false).expect("context");
    let entry = db::insert_dictionary_entry_returning(
        &db,
        "TechnicalTerm",
        Some("TechnikalTerm"),
        Some(context.id),
    )
    .expect("entry");
    let conn = db.lock().expect("lock");
    let correction_uuid = correction_row_uuid(&conn, context.id, entry.id);
    let op = super::protocol::SyncOp {
        table: "dictionary_corrections".to_string(),
        row_uuid: correction_uuid.clone(),
        op: "delete".to_string(),
        ts_ms: sync_store::now_ms() + 10_000,
        origin: uuid("remote-delete"),
        origin_seq: 1,
        payload: None,
    };
    let summary = engine::apply_ops(&conn, &[op]).expect("delete correction");
    assert!(summary.dictionary);
    assert!(summary.dictionary_corrections);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM dictionary"), 1);
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM dictionary_corrections WHERE uuid = ?1",
            rusqlite::params![correction_uuid],
            |r| r.get(0),
        )
        .expect("remaining correction count");
    assert_eq!(
        remaining, 0,
        "the row is removed without deleting the canonical term"
    );
}

#[test]
fn remote_context_delete_moves_corrections_to_everywhere() {
    let db = test_db(&uuid("context-delete"));
    let context = db::insert_context_returning(&db, "Temporary", None, None, None, None, false)
        .expect("context");
    let entry = db::insert_dictionary_entry_returning(
        &db,
        "RetainedTerm",
        Some("RetainedMistake"),
        Some(context.id),
    )
    .expect("entry");
    let conn = db.lock().expect("lock");
    let context_uuid = context_uuid(&conn, context.id);
    let correction_uuid = correction_row_uuid(&conn, context.id, entry.id);
    let delete = super::protocol::SyncOp {
        table: "contexts".to_string(),
        row_uuid: context_uuid,
        op: "delete".to_string(),
        ts_ms: sync_store::now_ms() + 10_000,
        origin: uuid("remote-context-delete"),
        origin_seq: 1,
        payload: None,
    };
    engine::apply_ops(&conn, &[delete]).expect("delete Context");
    let everywhere_id: i64 = conn
        .query_row("SELECT id FROM contexts WHERE is_everywhere = 1", [], |r| {
            r.get(0)
        })
        .expect("Everywhere");
    let moved_context_id: i64 = conn
        .query_row(
            "SELECT context_id FROM dictionary_corrections WHERE uuid = ?1",
            rusqlite::params![correction_uuid],
            |r| r.get(0),
        )
        .expect("moved correction");
    assert_eq!(moved_context_id, everywhere_id);
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM contexts WHERE name = 'Temporary'"
        ),
        0
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM dictionary_contexts
              WHERE context_id = (SELECT id FROM contexts WHERE is_everywhere = 1)"
        ),
        1
    );
}

#[test]
fn content_syncs_both_directions_without_duplicates() {
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));

    let entry_a =
        db::insert_dictionary_entry_returning(&a, "Groq", Some("Grock"), None).expect("a entry");
    let _snippet_b =
        db::insert_snippet_returning(&b, "addr", "123 Main St", "", None).expect("b snippet");
    let ctx_a =
        db::insert_context_returning(&a, "Work", None, None, None, None, false).expect("ctx");
    db::assign_context_target(&a, ctx_a.id, "code.exe").expect("target");
    db::set_dictionary_context_assignment(&a, ctx_a.id, entry_a.id, true).expect("assign");

    exchange(&a, &b);

    let conn_b = b.lock().expect("lock");
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM dictionary"), 1);
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM snippets"), 1);
    assert_eq!(
        count(
            &conn_b,
            "SELECT COUNT(*) FROM contexts WHERE is_everywhere = 0"
        ),
        1
    );
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM context_targets"), 1);
    assert_eq!(
        count(&conn_b, "SELECT COUNT(*) FROM dictionary_contexts"),
        2,
        "the canonical row remains assigned to Everywhere and is additionally shared with Work"
    );
    drop(conn_b);

    let conn_a = a.lock().expect("lock");
    assert_eq!(count(&conn_a, "SELECT COUNT(*) FROM snippets"), 1);
    let snippet_on_a: String = conn_a
        .query_row("SELECT expansion FROM snippets", [], |r| r.get(0))
        .expect("snippet");
    assert_eq!(snippet_on_a, "123 Main St");
    drop(conn_a);

    exchange(&a, &b);
    let conn_b = b.lock().expect("lock");
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM dictionary"), 1);
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM snippets"), 1);
}

#[test]
fn edits_and_deletes_propagate() {
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));

    let entry =
        db::insert_dictionary_entry_returning(&a, "Groq", Some("Grock"), None).expect("entry");
    exchange(&a, &b);
    {
        let conn = b.lock().expect("lock");
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM dictionary"), 1);
    }

    let local_id = {
        let conn = b.lock().expect("lock");
        conn.query_row("SELECT id FROM dictionary", [], |r| r.get(0))
            .expect("id")
    };
    db::update_dictionary_entry(&b, local_id, "Groq", Some("Groqck")).expect("edit");
    exchange(&a, &b);
    {
        let conn = a.lock().expect("lock");
        let mistake: String = conn
            .query_row(
                "SELECT c.mistake
                   FROM dictionary_corrections c
                  WHERE c.dictionary_id = ?1
                    AND c.context_id = (SELECT id FROM contexts WHERE is_everywhere = 1)",
                rusqlite::params![entry.id],
                |r| r.get(0),
            )
            .expect("mistake");
        assert_eq!(mistake, "Groqck", "B's edit reached A");
    }

    db::delete_dictionary_entry(&b, local_id).expect("delete on b");
    exchange(&a, &b);
    let conn_a = a.lock().expect("lock");
    assert_eq!(
        count(&conn_a, "SELECT COUNT(*) FROM dictionary"),
        0,
        "delete propagated"
    );
    drop(conn_a);
    let conn_b = b.lock().expect("lock");
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM dictionary"), 0);
}

#[test]
fn delete_loses_to_a_newer_edit() {
    let db = test_db(&uuid("aaaa"));
    let upsert = test_dictionary_op("term-x", 5_000);
    {
        let conn = db.lock().expect("lock");
        engine::apply_ops(&conn, std::slice::from_ref(&upsert)).expect("apply");
        let delete = super::protocol::SyncOp {
            table: "dictionary".to_string(),
            row_uuid: upsert.row_uuid.clone(),
            op: "delete".to_string(),
            ts_ms: 1_000,
            origin: uuid("origin"),
            origin_seq: 1_000,
            payload: None,
        };
        let summary = engine::apply_ops(&conn, &[delete]).expect("apply delete");
        assert_eq!(
            summary.skipped, 1,
            "older delete must lose to the newer edit"
        );
    }
    let conn = db.lock().expect("lock");
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM dictionary"), 1);
}

#[test]
fn natural_key_conflict_converges_to_one_row() {
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));

    db::insert_dictionary_entry_returning(&a, "Verenu", None, None).expect("a row");
    db::insert_dictionary_entry_returning(&b, "Verenu", None, None).expect("b row");
    exchange(&a, &b);

    for (name, db_handle) in [("a", &a), ("b", &b)] {
        let conn = db_handle.lock().expect("lock");
        let n = count(&conn, "SELECT COUNT(*) FROM dictionary");
        assert_eq!(n, 1, "device {name} should have exactly one Verenu entry");
        let uuids: Vec<String> = {
            let mut stmt = conn.prepare("SELECT uuid FROM dictionary").expect("q");
            let rows = stmt
                .query_map([], |r| r.get(0))
                .expect("map")
                .collect::<rusqlite::Result<Vec<_>>>()
                .expect("rows");
            rows
        };
        drop(conn);
        let other = if name == "a" { &b } else { &a };
        let conn_other = other.lock().expect("lock");
        let other_uuids: Vec<String> = {
            let mut stmt = conn_other
                .prepare("SELECT uuid FROM dictionary")
                .expect("q");
            stmt.query_map([], |r| r.get(0))
                .expect("map")
                .collect::<rusqlite::Result<Vec<_>>>()
                .expect("rows")
        };
        assert_eq!(uuids, other_uuids, "same row must win on both devices");
    }
}

#[test]
fn a_suggested_group_gives_way_to_one_made_by_hand() {
    let suggest = |db: &DbHandle| {
        let group = serde_json::from_value(serde_json::json!({
            "name": "Email", "icon": "mail", "tone": "formal", "cleanup_intensity": "medium",
            "custom_instructions": "Suggested.", "apps": [], "websites": ["mail.example.test"],
        })).expect("group");
        db::insert_suggested_groups(db, &[group]).expect("suggest").expect("added")[0]
    };
    let instructions = |db: &DbHandle| -> Vec<Option<String>> {
        db::query_contexts(db).expect("contexts").into_iter().filter(|c| !c.is_everywhere).map(|c| c.custom_instructions).collect()
    };
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));
    db::insert_context_returning(&a, "Email", None, None, None, Some("By hand."), false).expect("by hand");
    suggest(&b);
    exchange(&a, &b);
    assert_eq!(instructions(&a), [Some("By hand.".to_string())]);
    assert_eq!(instructions(&b), [Some("By hand.".to_string())]);

    // Without such a clash it syncs like any group, and so does taking it back.
    let c = test_db(&uuid("cccc"));
    let d = test_db(&uuid("dddd"));
    let id = suggest(&c);
    exchange(&c, &d);
    assert_eq!(instructions(&d), [Some("Suggested.".to_string())]);
    db::delete_context(&c, id).expect("undo");
    exchange(&c, &d);
    assert!(instructions(&d).is_empty());
}

#[test]
fn older_op_never_overwrites_newer() {
    let db = test_db(&uuid("aaaa"));
    let newer = test_dictionary_op("term-new", 5_000);
    {
        let conn = db.lock().expect("lock");
        engine::apply_ops(&conn, std::slice::from_ref(&newer)).expect("apply newer");
        let mut stale = newer.clone();
        stale.ts_ms = 999;
        stale.origin_seq = 999;
        let summary = engine::apply_ops(&conn, &[stale]).expect("apply stale");
        assert_eq!(summary.skipped, 1, "stale op should be skipped");
        assert_eq!(summary.applied, 0);
    }
    let conn = db.lock().expect("lock");
    let term: String = conn
        .query_row("SELECT term FROM dictionary", [], |r| r.get(0))
        .expect("term");
    assert_eq!(term, "term-new");
}

#[tokio::test]
async fn session_snapshot_seeds_a_new_device() {
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));

    for i in 0..5 {
        db::insert_dictionary_entry_returning(&a, &format!("term{i}"), None, None).expect("entry");
    }
    db::insert_snippet_returning(&a, "sig", "Best regards", "", None).expect("snippet");
    let ctx =
        db::insert_context_returning(&a, "Meetings", None, None, None, None, false).expect("ctx");
    db::assign_context_website(&a, ctx.id, "meet.example.com").expect("site");

    let host_a = TestHost::new(&uuid("aaaa"));
    let host_b = TestHost::new(&uuid("bbbb"));
    let (mut side_a, mut side_b) = tokio::io::duplex(1024 * 1024);

    pair_test_dbs(&a, &b, &host_a.uuid, &host_b.uuid);
    let peer_a = peer_of(&host_b.uuid);
    let peer_b = peer_of(&host_a.uuid);
    let (session_a, session_b) = tokio::join!(
        engine::run_session(&a, &host_a, &mut side_a, true, &peer_a),
        engine::run_session(&b, &host_b, &mut side_b, false, &peer_b),
    );
    session_a.expect("session a");
    session_b.expect("session b");

    let conn_b = b.lock().expect("lock");
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM dictionary"), 5);
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM snippets"), 1);
    assert_eq!(
        count(&conn_b, "SELECT COUNT(*) FROM context_website_targets"),
        1
    );
    let recv_cursor = sync_store::peer_recv_cursor(&conn_b, &host_a.uuid).expect("pos");
    assert!(recv_cursor > 0, "B should have recorded A's log position");
    drop(conn_b);
    let conn_a = a.lock().expect("lock");
    let (_, needs_snapshot) = sync_store::peer_send_position(&conn_a, &host_b.uuid).expect("pos");
    assert!(!needs_snapshot, "A should have cleared the snapshot flag");
}

#[tokio::test]
async fn responder_continues_after_dispatcher_consumes_hello() {
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));
    let host_a = TestHost::new(&uuid("aaaa"));
    let host_b = TestHost::new(&uuid("bbbb"));
    pair_test_dbs(&a, &b, &host_a.uuid, &host_b.uuid);

    let (mut side_a, mut side_b) = tokio::io::duplex(1024 * 1024);
    let peer_a = peer_of(&host_b.uuid);
    let peer_b = peer_of(&host_a.uuid);
    let (initiator, responder) = tokio::join!(
        engine::run_session(&a, &host_a, &mut side_a, true, &peer_a),
        async {
            let hello = match super::protocol::read_message(&mut side_b)
                .await
                .expect("dispatcher reads hello")
            {
                Message::Hello(hello) => hello,
                other => panic!("expected hello, got {other:?}"),
            };
            engine::run_session_after_hello(&b, &host_b, &mut side_b, false, &peer_b, Some(hello))
                .await
        }
    );
    initiator.expect("initiator completes");
    responder.expect("responder completes");
}

#[tokio::test]
async fn session_does_not_hold_database_lock_while_building_settings() {
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));
    let host_a = TestHost::new(&uuid("aaaa")).with_db_probe(&a);
    let host_b = TestHost::new(&uuid("bbbb")).with_db_probe(&b);

    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        run_two_sessions(&a, &b, &host_a, &host_b),
    )
    .await
    .expect("production-style settings lookup must not deadlock");
}

#[test]
fn stale_snapshot_does_not_overwrite_newer_local_row() {
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));
    let old = test_dictionary_op("snapshot-old", 1_000);
    let mut newer = old.clone();
    newer.ts_ms = 5_000;
    newer.origin_seq = 5_000;
    newer.payload = Some(json!({
        "term": "local-newer",
        "mistake": null,
        "auto_learned": false,
        "correction_count": 0,
        "confidence_tier": "manual",
        "last_seen_at": null,
        "created_at": "2026-01-01 00:00:00",
    }));

    {
        let conn = a.lock().expect("lock");
        engine::apply_ops(&conn, &[old]).expect("old row");
    }
    {
        let conn = b.lock().expect("lock");
        engine::apply_ops(&conn, &[newer]).expect("newer row");
    }

    let snapshot = {
        let conn = a.lock().expect("lock");
        let mut progress = engine::SnapshotProgress::default();
        let mut snapshot = Vec::new();
        loop {
            let (ops, _cursor, done) =
                engine::collect_ops(&conn, 0, true, 1, &mut progress).expect("collect snapshot");
            snapshot.extend(ops);
            if done {
                break;
            }
        }
        snapshot
    };
    {
        let conn = b.lock().expect("lock");
        engine::apply_ops(&conn, &snapshot).expect("apply snapshot");
        let term: String = conn
            .query_row("SELECT term FROM dictionary", [], |r| r.get(0))
            .expect("term");
        assert_eq!(term, "local-newer");
    }
}

#[test]
fn snapshot_contains_current_tombstones_for_rejoining_peers() {
    let db = test_db(&uuid("tombstone-source"));
    let entry = db::insert_dictionary_entry_returning(&db, "gone", None, None).expect("entry");
    db::delete_dictionary_entry(&db, entry.id).expect("delete");

    let conn = db.lock().expect("lock");
    let mut progress = engine::SnapshotProgress::default();
    let mut ops = Vec::new();
    loop {
        let (batch, _cursor, done) =
            engine::collect_ops(&conn, 0, true, 10, &mut progress).expect("snapshot");
        ops.extend(batch);
        if done {
            break;
        }
    }
    assert!(
        ops.iter()
            .any(|op| op.is_delete() && op.table == "dictionary"),
        "a resnapshot must carry retained deletes, not only live rows"
    );
}

#[test]
fn re_pairing_an_old_snapshot_does_not_restore_a_deleted_dictionary_entry() {
    let source_uuid = uuid("re-pair-source");
    let peer_uuid = uuid("re-pair-stale");
    let source = test_db(&source_uuid);
    let stale = test_db(&peer_uuid);
    let entry =
        db::insert_dictionary_entry_returning(&source, "synthetic-deleted-term", None, None)
            .expect("entry");
    exchange(&source, &stale);
    db::delete_dictionary_entry(&source, entry.id).expect("delete while peer is offline");

    let year = 365 * 24 * 60 * 60 * 1000i64;
    for db in [&source, &stale] {
        db.lock()
            .expect("lock")
            .execute("UPDATE sync_log SET ts_ms = ts_ms - ?1", [year])
            .expect("age operations");
    }
    {
        let conn = source.lock().expect("source lock");
        sync_store::compact_log(&conn).expect("compact with no connected peer");
        sync_store::upsert_peer(
            &conn,
            &peer_uuid,
            "Repaired device",
            "synthetic-fingerprint",
        )
        .expect("re-pair stale device");
    }

    for (from, to) in [(&stale, &source), (&source, &stale)] {
        let mut progress = engine::SnapshotProgress::default();
        loop {
            let (ops, _, done) =
                engine::collect_ops(&from.lock().expect("sender"), 0, true, 10, &mut progress)
                    .expect("snapshot");
            engine::apply_ops(&to.lock().expect("receiver"), &ops).expect("apply snapshot");
            if done {
                break;
            }
        }
    }
    for db in [&source, &stale] {
        assert_eq!(
            count(&db.lock().expect("lock"), "SELECT COUNT(*) FROM dictionary"),
            0
        );
    }
}

#[test]
fn tombstones_survive_compaction_after_the_peer_safety_window() {
    let db = test_db(&uuid("tombstone-expiry"));
    let entry = db::insert_dictionary_entry_returning(&db, "gone", None, None).expect("entry");
    db::delete_dictionary_entry(&db, entry.id).expect("delete");

    let conn = db.lock().expect("lock");
    let row_uuid: String = conn
        .query_row(
            "SELECT row_uuid FROM sync_log
             WHERE table_name = 'dictionary' AND op = 'delete'
             ORDER BY seq DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("tombstone uuid");
    let old_ms = sync_store::now_ms().saturating_sub(365 * 24 * 60 * 60 * 1000);
    conn.execute(
        "UPDATE sync_log SET ts_ms = ?1 WHERE table_name = 'dictionary' AND row_uuid = ?2 AND op = 'delete'",
        rusqlite::params![old_ms, row_uuid],
    )
    .expect("backdate tombstone");

    sync_store::compact_log(&conn).expect("compact");
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM sync_log WHERE table_name = 'dictionary' AND row_uuid = ?1 AND op = 'delete'",
            rusqlite::params![row_uuid],
            |row| row.get::<_, i64>(0),
        ).expect("tombstone count"),
        1
    );
}

#[test]
fn stale_peers_are_resnapshotted_without_forgetting_their_deletes() {
    let db = test_db(&uuid("stale-source"));
    let peer = uuid("stale-peer");
    {
        let conn = db.lock().expect("lock");
        sync_store::upsert_peer(&conn, &peer, "Stale", "fp").expect("peer");
        conn.execute(
            "UPDATE sync_peers
             SET last_sync_at = datetime('now', '-31 days'),
                 needs_snapshot = 0,
                 send_cursor = 1",
            [],
        )
        .expect("backdate stale peer");
        let result = sync_store::maintain_peer_lifecycle(&conn).expect("lifecycle");
        assert_eq!(result, (1, 0));
        let (_, needs_snapshot) = sync_store::peer_send_position(&conn, &peer).expect("position");
        assert!(needs_snapshot);

        conn.execute(
            "UPDATE sync_peers SET last_sync_at = datetime('now', '-181 days')",
            [],
        )
        .expect("backdate expired peer");
        let result = sync_store::maintain_peer_lifecycle(&conn).expect("lifecycle repeat");
        assert_eq!(result, (0, 0));
        assert!(sync_store::get_peer(&conn, &peer)
            .expect("peer query")
            .is_some());
    }
}

#[test]
fn compaction_is_safe_without_a_successful_sync_session() {
    let db = test_db(&uuid("compact-source"));
    let entry = db::insert_dictionary_entry_returning(&db, "first", None, None).expect("entry");
    db::update_dictionary_entry(&db, entry.id, "second", None).expect("update");
    let conn = db.lock().expect("lock");
    let before = count(&conn, "SELECT COUNT(*) FROM sync_log");
    let removed = sync_store::compact_log(&conn).expect("compact");
    let after = count(&conn, "SELECT COUNT(*) FROM sync_log");
    assert!(before > after);
    assert_eq!(removed, before as usize - after as usize);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM dictionary"), 1);
}

#[tokio::test]
async fn session_exchanges_large_metadata_between_compression_capable_peers() {
    let a = test_db(&uuid("metadata-a"));
    let b = test_db(&uuid("metadata-b"));
    let host_a = TestHost::new(&uuid("metadata-a"));
    let host_b = TestHost::new(&uuid("metadata-b"));
    let key = crate::data::store::CLEANUP_PROMPT_OVERRIDE;
    let value = json!("Synthetic instructions. ".repeat(100));
    host_a.settings.lock().unwrap().insert(key.into(), value.clone());
    host_a.stamps.lock().unwrap().insert(key.into(), (1, host_a.uuid.clone()));
    run_two_sessions(&a, &b, &host_a, &host_b).await;
    assert_eq!(host_b.settings.lock().unwrap().get(key), Some(&value));
}

#[tokio::test]
async fn session_exchanges_changes_incrementally() {
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));
    let host_a = TestHost::new(&uuid("aaaa"));
    let host_b = TestHost::new(&uuid("bbbb"));

    db::insert_dictionary_entry_returning(&a, "one", None, None).expect("entry");
    run_two_sessions(&a, &b, &host_a, &host_b).await;
    {
        let conn_b = b.lock().expect("lock");
        assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM dictionary"), 1);
    }

    db::insert_dictionary_entry_returning(&a, "from-a", None, None).expect("a entry");
    db::insert_snippet_returning(&b, "from-b", "B", "", None).expect("b snippet");
    run_two_sessions(&a, &b, &host_a, &host_b).await;

    let conn_a = a.lock().expect("lock");
    assert_eq!(count(&conn_a, "SELECT COUNT(*) FROM dictionary"), 2);
    assert_eq!(count(&conn_a, "SELECT COUNT(*) FROM snippets"), 1);
    drop(conn_a);
    let conn_b = b.lock().expect("lock");
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM dictionary"), 2);
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM snippets"), 1);
}

/// A version from before the lasting link has the same limit as every other one.
#[tokio::test(start_paused = true)]
async fn an_older_version_that_sends_too_much_waits_and_loses_nothing() {
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));
    let host_a = TestHost::new(&uuid("aaaa"));
    let mut host_b = TestHost::new(&uuid("bbbb"));
    let quota = super::limits::Quota::default();
    host_b.quota = Some(quota.clone());
    db::insert_dictionary_entry_returning(&a, "one", None, None).expect("entry");
    run_two_sessions(&a, &b, &host_a, &host_b).await;

    for _ in 0..600 + 80 { quota.spend(super::limits::Kind::Changes); }
    db::insert_dictionary_entry_returning(&a, "two", None, None).expect("entry");
    let started = tokio::time::Instant::now();
    run_two_sessions(&a, &b, &host_a, &host_b).await;
    assert!(started.elapsed() >= std::time::Duration::from_secs(2), "{:?}", started.elapsed());
    assert_eq!(count(&b.lock().expect("lock"), "SELECT COUNT(*) FROM dictionary"), 2);
}

async fn run_two_sessions(a: &DbHandle, b: &DbHandle, host_a: &TestHost, host_b: &TestHost) {
    for (db, peer_uuid) in [(a, &host_b.uuid), (b, &host_a.uuid)] {
        let conn = db.lock().expect("lock");
        if sync_store::get_peer(&conn, peer_uuid)
            .expect("peer")
            .is_none()
        {
            sync_store::upsert_peer(&conn, peer_uuid, "Peer", "test-pin").expect("pair");
        }
    }
    let (mut side_a, mut side_b) = tokio::io::duplex(1024 * 1024);
    let peer_a = peer_of(&host_b.uuid);
    let peer_b = peer_of(&host_a.uuid);
    let (r1, r2) = tokio::join!(
        engine::run_session(a, host_a, &mut side_a, true, &peer_a),
        engine::run_session(b, host_b, &mut side_b, false, &peer_b),
    );
    r1.expect("session a");
    r2.expect("session b");
}

#[tokio::test]
async fn lifetime_counters_merge_without_double_counting() {
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));
    let host_a = TestHost::new(&uuid("aaaa"));
    let host_b = TestHost::new(&uuid("bbbb"));

    db::insert_transcription_returning(
        &a,
        "one two three",
        "one two three",
        3,
        6_000,
        "",
        None,
        None,
    )
    .expect("transcribe a");
    db::insert_transcription_returning(&b, "hello world", "hello world", 2, 4_000, "", None, None)
        .expect("transcribe b");

    run_two_sessions(&a, &b, &host_a, &host_b).await;

    for (name, handle) in [("a", &a), ("b", &b)] {
        let conn = handle.lock().expect("lock");
        let (words, _fixes) = sync_store::effective_lifetime_totals(&conn).expect("totals");
        assert_eq!(words, 5, "device {name} merged word count");
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM transcriptions"), 2);
        let raw: String = conn
            .query_row(
                "SELECT raw_text FROM transcriptions WHERE words = 3",
                [],
                |r| r.get(0),
            )
            .expect("row");
        assert_eq!(raw, "one two three");
    }
}

#[tokio::test]
async fn settings_lww_applies_newer_remote_value() {
    let a = test_db(&uuid("aaaa"));
    let b = test_db(&uuid("bbbb"));
    let host_a = TestHost::new(&uuid("aaaa"));
    let host_b = TestHost::new(&uuid("bbbb"));

    let base = sync_store::now_ms();
    host_a
        .settings
        .lock()
        .expect("s")
        .insert("default_tone".to_string(), json!("formal"));
    host_a.stamps.lock().expect("s").insert(
        "default_tone".to_string(),
        (base + 5_000, host_a.uuid.clone()),
    );

    run_two_sessions(&a, &b, &host_a, &host_b).await;
    let applied = host_b
        .settings
        .lock()
        .expect("s")
        .get("default_tone")
        .cloned();
    assert_eq!(applied, Some(json!("formal")), "newer remote setting wins");

    host_b
        .settings
        .lock()
        .expect("s")
        .insert("default_tone".to_string(), json!("casual"));
    host_b.stamps.lock().expect("s").insert(
        "default_tone".to_string(),
        (base + 1_000, host_b.uuid.clone()),
    );
    {
        let conn = b.lock().expect("lock");
        sync_store::set_setting_stamp(&conn, "default_tone", base + 1_000, &host_b.uuid)
            .expect("stamp");
    }
    run_two_sessions(&a, &b, &host_a, &host_b).await;
    let applied = host_b
        .settings
        .lock()
        .expect("s")
        .get("default_tone")
        .cloned();
    assert_eq!(applied, Some(json!("formal")), "older local value loses");
}

#[test]
fn newer_remote_settings_are_applied_in_one_batch() {
    let db = test_db(&uuid("batch"));
    let host = TestHost::new(&uuid("batch-host"));
    let now = sync_store::now_ms();
    let records = vec![
        super::protocol::SettingRecord {
            key: "default_tone".to_string(),
            value: json!("formal"),
            ts_ms: now + 1,
            origin: uuid("remote-a"),
        },
        super::protocol::SettingRecord {
            key: "cleanup_intensity".to_string(),
            value: json!("high"),
            ts_ms: now + 2,
            origin: uuid("remote-a"),
        },
    ];
    let applied = {
        let conn = db.lock().expect("lock");
        engine::apply_settings_exchange(&conn, &host, &records).expect("settings")
    };
    assert_eq!(applied, 2);
    assert_eq!(
        host.setting_batch_calls
            .load(std::sync::atomic::Ordering::Relaxed),
        1,
        "one settings document write should cover the exchange"
    );
}

#[tokio::test]
async fn a_device_paired_during_setup_takes_the_settings_of_the_other_one() {
    let (a, b) = (test_db(&uuid("settled")), test_db(&uuid("fresh")));
    let (host_a, host_b) = (TestHost::new(&uuid("settled")), TestHost::new(&uuid("fresh")));
    host_a.settings.lock().expect("s").insert("default_tone".into(), json!("formal"));
    host_b.settings.lock().expect("s").insert("default_tone".into(), json!("casual"));
    {
        // Setup on the new device answered last, long after the other one.
        let conn = a.lock().expect("lock");
        sync_store::set_setting_stamp(&conn, "default_tone", 1_000, &uuid("settled")).expect("stamp");
        host_a.stamps.lock().expect("s").insert("default_tone".into(), (1_000, uuid("settled")));
        let conn = b.lock().expect("lock");
        let keys = ["default_tone".to_string()];
        sync_store::set_setting_stamp(&conn, "default_tone", sync_store::now_ms(), &uuid("fresh")).expect("stamp");
        sync_store::yield_setting_stamps(&conn, &uuid("fresh"), &keys).expect("yield");
        sync_store::seed_setting_stamps(&conn, &uuid("fresh"), &keys).expect("seed");
        let stamp = sync_store::get_setting_stamp(&conn, "default_tone").expect("read").expect("stamp");
        host_b.stamps.lock().expect("s").insert("default_tone".into(), (stamp.ts_ms, stamp.origin));
    }
    run_two_sessions(&a, &b, &host_a, &host_b).await;
    for host in [&host_a, &host_b] {
        assert_eq!(host.settings.lock().expect("s").get("default_tone"), Some(&json!("formal")));
    }
}

#[test]
fn a_second_device_paired_during_setup_does_not_replace_what_the_first_one_brought() {
    let db = test_db(&uuid("fresh"));
    let conn = db.lock().expect("lock");
    sync_store::upsert_peer(&conn, &uuid("first"), "First", "fp").expect("peer");
    sync_store::set_setting_stamp(&conn, "default_tone", 1_000, &uuid("first")).expect("stamp");
    sync_store::yield_setting_stamps(&conn, &uuid("fresh"), &["default_tone".to_string()]).expect("yield");
    let stamp = sync_store::get_setting_stamp(&conn, "default_tone").expect("read").expect("stamp");
    assert_eq!((stamp.ts_ms, stamp.origin), (1_000, uuid("first")));
}

#[test]
fn failed_remote_settings_batch_does_not_record_stamps() {
    let db = test_db(&uuid("failed-batch"));
    let host = TestHost::new(&uuid("failed-batch-host")).with_failing_setting_batch();
    let record = super::protocol::SettingRecord {
        key: "default_tone".to_string(),
        value: json!("formal"),
        ts_ms: sync_store::now_ms() + 1,
        origin: uuid("remote-failure"),
    };

    let applied = {
        let conn = db.lock().expect("lock");
        engine::apply_settings_exchange(&conn, &host, &[record])
    };
    assert!(
        applied.is_err(),
        "failed persistence must fail the sync session"
    );
    assert!(host.settings.lock().expect("settings").is_empty());
    let conn = db.lock().expect("lock");
    assert!(
        sync_store::get_setting_stamp(&conn, "default_tone")
            .expect("stamp lookup")
            .is_none(),
        "a failed persistence batch must not be stamped"
    );
}

#[test]
fn syncable_settings_exclude_device_local_keys() {
    for key in [
        crate::data::store::KEY_GROQ,
        crate::data::store::KEY_OPENAI,
        crate::data::store::KEY_GOOGLE,
        crate::data::store::KEY_ASSEMBLYAI,
        crate::data::store::MICROPHONE_DEVICE,
        crate::data::store::MIC_GAIN,
        crate::data::store::HOTKEY,
        crate::data::store::AUTOSTART_ENABLED,
        crate::data::store::SETUP_COMPLETE,
        crate::data::store::FORCE_SETUP_ON_LAUNCH,
        crate::data::store::NOISE_REDUCTION,
        crate::data::store::MUTE_AUDIO,
        crate::data::store::EXCLUSIVE_MIC,
        crate::data::store::PAUSE_MEDIA_DURING_DICTATION,
        crate::data::store::PLAY_START_STOP_SOUNDS,
        crate::data::store::SOUND_EFFECTS_VOLUME,
        crate::data::store::APPEARANCE_MODE,
        crate::data::store::CUSTOM_THEME,
        crate::data::store::APP_MAPPINGS,
        crate::data::store::CLIPBOARD_PHRASE,
        crate::data::store::CLIPBOARD_PHRASE_ENABLED,
        crate::data::store::BETA_UPDATES_ENABLED,
        crate::data::store::LOCAL_MODEL_MEMORY_POLICY,
        crate::data::store::HISTORY_RETENTION,
        crate::data::store::SYNC_PEER_ADDRESSES,
        crate::data::store::SYNC_MUTING_ENABLED,
        crate::data::store::SYNC_MUTE_ALLOWED,
        crate::data::store::SYNC_PAUSE_MEDIA,
        crate::data::store::TRANSCRIPTION_PROVIDER,
        crate::data::store::CLEANUP_PROVIDER,
        crate::data::store::TRANSCRIPTION_MODEL,
        crate::data::store::CLEANUP_MODEL,
        crate::data::store::TRANSCRIPTION_MODELS_BY_PROVIDER,
        crate::data::store::CLEANUP_MODELS_BY_PROVIDER,
        crate::data::store::TRANSCRIPTION_DEFAULT_MODEL,
        crate::data::store::CLEANUP_DEFAULT_MODEL,
        crate::data::store::TRANSCRIPTION_FALLBACK_MODELS,
        crate::data::store::CLEANUP_FALLBACK_MODELS,
        crate::data::store::DUAL_TRANSCRIPTION_ENABLED,
    ] {
        assert!(
            !SYNCABLE_SETTINGS.contains(&key),
            "{key} must stay device-local"
        );
    }
}

#[test]
fn explicit_history_deletion_syncs_and_rejects_stale_history() {
    let a = test_db(&uuid("explicit-delete-a"));
    let b = test_db(&uuid("explicit-delete-b"));
    let entry = db::insert_transcription_returning(&a, "synthetic", "synthetic", 1, 1000, "test", None, None).unwrap();
    db::insert_api_calls(&a, &[db::ApiCall { transcription_id: entry.id, model: "synthetic-model".into(), provider: "synthetic".into(), task: "transcription".into(), audio_ms: 1000, input_chars: 0, output_chars: 0, created_at: entry.created_at.clone() }]).unwrap();
    let stale = {
        let conn = a.lock().unwrap();
        let mut progress = engine::SnapshotProgress::default();
        engine::collect_ops(&conn, 0, true, 10_000, &mut progress).unwrap().0
    };
    exchange(&a, &b);
    assert_eq!(count(&b.lock().unwrap(), "SELECT COUNT(*) FROM transcriptions"), 1);
    db::delete_history_entry(&a, entry.id).unwrap();
    exchange(&a, &b);
    assert_eq!(count(&b.lock().unwrap(), "SELECT COUNT(*) FROM transcriptions"), 0);
    assert!(stale.iter().any(|op| op.table == "api_calls"));
    let summary = engine::apply_ops(&b.lock().unwrap(), &stale).unwrap();
    assert!(!summary.deferred, "stale provider calls must not stall sync");
    assert_eq!(count(&b.lock().unwrap(), "SELECT COUNT(*) FROM transcriptions"), 0);
}

#[test]
fn remote_transcription_deletes_do_not_erase_local_history() {
    let db = test_db(&uuid("cccc"));
    db::insert_transcription_returning(
        &db,
        "history text",
        "history text",
        2,
        1_000,
        "test",
        None,
        None,
    )
    .expect("transcription");
    let transcription_uuid: String = {
        let conn = db.lock().expect("lock");
        conn.query_row("SELECT uuid FROM transcriptions LIMIT 1", [], |r| r.get(0))
            .expect("uuid")
    };

    let op = super::protocol::SyncOp {
        table: "transcriptions".to_string(),
        row_uuid: transcription_uuid,
        op: "delete".to_string(),
        ts_ms: sync_store::now_ms() + 1,
        origin: uuid("peer"),
        origin_seq: 1,
        payload: None,
    };
    let summary = {
        let conn = db.lock().expect("lock");
        engine::apply_ops(&conn, &[op]).expect("apply delete")
    };
    assert_eq!(summary.applied, 0);
    let conn = db.lock().expect("lock");
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM transcriptions"), 1);
}

#[test]
fn stale_peer_resnapshot_keeps_tombstones_and_rejects_its_old_row() {
    let db = test_db(&uuid("tombstone-local"));
    let row_uuid = uuid("deleted-dictionary");
    let delete_stamp = sync_store::now_ms();
    let delete = super::protocol::SyncOp {
        table: "dictionary".to_string(),
        row_uuid: row_uuid.clone(),
        op: "delete".to_string(),
        ts_ms: delete_stamp,
        origin: uuid("local-origin"),
        origin_seq: 1,
        payload: None,
    };
    {
        let conn = db.lock().expect("lock");
        engine::apply_ops(&conn, &[delete]).expect("apply deletion");
        sync_store::upsert_peer(&conn, &uuid("stale-peer"), "old device", "fp").expect("pair peer");
        conn.execute(
            "UPDATE sync_peers SET last_sync_at = datetime('now', '-365 days')",
            [],
        )
        .expect("age peer");
        sync_store::compact_log(&conn).expect("compact");
        assert_eq!(
            count(&conn, "SELECT COUNT(*) FROM sync_peers"),
            1,
            "an old device stays paired and is forced through a full snapshot"
        );
        assert_eq!(
            conn.query_row(
                "SELECT COUNT(*) FROM sync_log WHERE table_name = 'dictionary' AND row_uuid = ?1 AND op = 'delete'",
                [&row_uuid], |row| row.get::<_, i64>(0),
            ).expect("retained deletion stamp"),
            1,
            "compaction must retain the delete stamp"
        );
    }

    let old_upsert = super::protocol::SyncOp {
        table: "dictionary".to_string(),
        row_uuid,
        op: "upsert".to_string(),
        ts_ms: delete_stamp.saturating_sub(1),
        origin: uuid("stale-peer"),
        origin_seq: 1,
        payload: Some(json!({
            "term": "resurrect-me",
            "mistake": null,
            "auto_learned": false,
            "correction_count": 0,
            "confidence_tier": "low",
            "last_seen_at": null,
            "created_at": "2026-01-01 00:00:00"
        })),
    };
    let conn = db.lock().expect("lock");
    let summary = engine::apply_ops(&conn, &[old_upsert]).expect("apply old snapshot row");
    assert_eq!(summary.applied, 0);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM dictionary"), 0);
}

fn test_context_op(
    name: &str,
    ts_ms: i64,
    executable: &str,
    platform: Option<&str>,
) -> super::protocol::SyncOp {
    super::protocol::SyncOp {
        table: "contexts".to_string(),
        row_uuid: uuid(name),
        op: "upsert".to_string(),
        ts_ms,
        origin: uuid("origin"),
        origin_seq: ts_ms,
        payload: Some(json!({
            "name": name,
            "is_everywhere": false,
            "icon": null,
            "tone": null,
            "cleanup_intensity": null,
            "color": null,
            "custom_instructions": null,
            "contextual_formatting_disabled": false,
            "pinned_at": null,
            "created_at": "2026-01-01 00:00:00",
            "updated_at": "2026-01-01 00:00:00",
            "targets": [{"executable": executable, "platform": platform}],
            "websites": [],
            "dictionary_uuids": [],
            "snippet_uuids": [],
        })),
    }
}

#[test]
fn resolved_context_target_survives_a_later_unresolved_resync() {
    let db = test_db(&uuid("cccc"));
    let conn = db.lock().expect("lock");

    engine::apply_ops(
        &conn,
        &[test_context_op(
            "Editor Group",
            100,
            "?::antigravity ide.exe",
            None,
        )],
    )
    .expect("apply unresolved");
    let context_id: i64 = conn
        .query_row(
            "SELECT id FROM contexts WHERE name = 'Editor Group'",
            [],
            |r| r.get(0),
        )
        .expect("context id");

    let my_platform = db::current_platform_tag();
    conn.execute(
        "UPDATE context_targets SET executable = 'antigravity.app', platform = ?1 WHERE context_id = ?2",
        rusqlite::params![my_platform, context_id],
    )
    .expect("simulate local fix");

    let resync_ts = sync_store::now_ms() + 1;
    let summary = engine::apply_ops(
        &conn,
        &[test_context_op(
            "Editor Group",
            resync_ts,
            "?::antigravity ide.exe",
            None,
        )],
    )
    .expect("apply resync");
    assert_eq!(
        summary.applied, 1,
        "the resync op must actually apply, not be skipped as stale"
    );

    let mut stmt = conn
        .prepare("SELECT executable, platform FROM context_targets WHERE context_id = ?1")
        .expect("prepare");
    let rows: Vec<(String, Option<String>)> = stmt
        .query_map(rusqlite::params![context_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .expect("query")
        .collect::<rusqlite::Result<_>>()
        .expect("collect");
    assert!(
        rows.contains(&(
            "antigravity.app".to_string(),
            my_platform.map(str::to_string)
        )),
        "the manually-fixed target must survive the worse resync unchanged, got {rows:?}"
    );
}

#[test]
fn context_app_matching_uses_local_name_and_rejects_weak_matches() {
    use crate::system::apps::InstalledApp;
    let apps = vec![
        InstalledApp {
            name: "Visual Studio Code".to_string(),
            exe: "code.exe".to_string(),
            developer: None,
        },
        InstalledApp {
            name: "Google Chrome".to_string(),
            exe: "chrome.exe".to_string(),
            developer: None,
        },
    ];
    let matched = super::manager::closest_installed_app("Visual Studio Code.app", &apps)
        .expect("cross-platform name match");
    assert_eq!(matched.exe, "code.exe");
    assert!(super::manager::closest_installed_app("Completely Different.app", &apps).is_none());
}

#[tokio::test]
async fn compressed_sync_batch_has_a_wire_budget_and_round_trips() {
    crate::legal_consent::enable_test_consent();
    use super::protocol::{read_message, send_message_with_compression, OpsBatch, SyncOp};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let ops = (0..100).map(|i| SyncOp {
        table: "transcriptions".into(), row_uuid: format!("{i:036}"), op: "upsert".into(),
        ts_ms: 1767225600000, origin: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(), origin_seq: i,
        payload: Some(json!({"raw_text":"Synthetic history fixture", "clean_text":"Synthetic history fixture."})),
    }).collect();
    let message = Message::Ops(OpsBatch { ops, cursor: 100, done: true, snapshot: false });
    let (mut sender, mut receiver) = tokio::io::duplex(128 * 1024);
    send_message_with_compression(&mut sender, message.clone(), true).await.unwrap();
    sender.shutdown().await.unwrap();
    let mut wire = Vec::new();
    receiver.read_to_end(&mut wire).await.unwrap();
    assert!(wire.len() <= 1127, "compressed batch budget exceeded: {} bytes", wire.len());
    assert_ne!(wire[0] & 0x80, 0);
    let decoded = read_message(&mut wire.as_slice()).await.unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), serde_json::to_value(&message).unwrap());
    let (mut sender, mut receiver) = tokio::io::duplex(128 * 1024);
    send_message_with_compression(&mut sender, message.clone(), false).await.unwrap();
    sender.shutdown().await.unwrap();
    let mut legacy_wire = Vec::new();
    receiver.read_to_end(&mut legacy_wire).await.unwrap();
    assert_eq!(legacy_wire[0] & 0x80, 0, "old peers must receive uncompressed frames");
    assert_eq!(serde_json::to_value(read_message(&mut legacy_wire.as_slice()).await.unwrap()).unwrap(), serde_json::to_value(message).unwrap());
}

#[tokio::test]
async fn compressed_frames_reject_expansion_past_declared_size() {
    crate::legal_consent::enable_test_consent();
    use std::io::Write;
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(b"oversized").unwrap();
    let compressed = gzip.finish().unwrap();
    let mut wire = Vec::new();
    wire.extend_from_slice(&((compressed.len() as u32 + 4) | 0x8000_0000).to_be_bytes());
    wire.extend_from_slice(&1u32.to_be_bytes());
    wire.extend_from_slice(&compressed);
    assert!(super::protocol::read_message(&mut wire.as_slice()).await.is_err());
    wire[4..8].copy_from_slice(&100u32.to_be_bytes());
    let error = super::protocol::read_message(&mut wire.as_slice()).await.unwrap_err();
    assert!(!super::manager::should_try_next_address(&error));
    let body = serde_json::to_vec(&Message::SyncDone).unwrap();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(&body).unwrap();
    let valid = gzip.finish().unwrap();
    let mut trailing = Vec::new();
    trailing.extend_from_slice(&((valid.len() as u32 + 4) | 0x8000_0000).to_be_bytes());
    trailing.extend_from_slice(&(body.len() as u32).to_be_bytes());
    trailing.extend_from_slice(&valid);
    assert!(super::protocol::read_message(&mut trailing.as_slice()).await.is_ok());
    trailing[..4].copy_from_slice(&((valid.len() as u32 + 5) | 0x8000_0000).to_be_bytes());
    trailing.push(0);
    assert!(super::protocol::read_message(&mut trailing.as_slice()).await.is_err());
    let mut too_large = Vec::new();
    too_large.extend_from_slice(&0x8000_0004u32.to_be_bytes());
    too_large.extend_from_slice(&(super::protocol::MAX_MESSAGE_BYTES + 1).to_be_bytes());
    assert!(super::protocol::read_message(&mut too_large.as_slice()).await.is_err());
}

#[test]
fn old_hello_defaults_to_uncompressed() {
    let hello: super::protocol::Hello = serde_json::from_value(json!({
        "device_uuid":"peer", "device_name":"Peer", "protocol":3, "app_version":"old"
    })).unwrap();
    assert!(!hello.compressed_frames);
    assert!(serde_json::to_value(hello).unwrap().get("z").is_none());
}

#[tokio::test]
async fn small_sync_frame_uses_one_write_and_exact_wire_budget() {
    crate::legal_consent::enable_test_consent();
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use tokio::io::AsyncWrite;

    #[derive(Default)]
    struct RecordingWriter {
        bytes: Vec<u8>,
        writes: usize,
    }
    impl AsyncWrite for RecordingWriter {
        fn poll_write(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            bytes: &[u8],
        ) -> Poll<std::io::Result<usize>> {
            self.writes += 1;
            self.bytes.extend_from_slice(bytes);
            Poll::Ready(Ok(bytes.len()))
        }
        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    let mut writer = RecordingWriter::default();
    super::protocol::send_message(&mut writer, Message::Ack { seq: 123 }).await.unwrap();
    let body = br#"{"type":"ack","seq":123}"#;
    assert_eq!(writer.writes, 1, "a small frame should fit in one TLS write");
    assert_eq!(writer.bytes.len(), 28, "wire budget includes the four-byte frame header");
    assert_eq!(&writer.bytes[..4], &(body.len() as u32).to_be_bytes());
    assert_eq!(&writer.bytes[4..], body);
}

#[tokio::test]
async fn messages_roundtrip_through_the_framer() {
    crate::legal_consent::enable_test_consent();
    use super::protocol::{read_message, send_message};
    let (mut client, mut server) = tokio::io::duplex(64 * 1024);
    let hello = Message::Hello(super::protocol::Hello {
        device_uuid: "device-1".to_string(),
        device_name: "Device One".to_string(),
        protocol: super::protocol::PROTOCOL_VERSION,
        app_version: "0.0.0".to_string(),
        activity_receipts: true,
        cleanup_cache: true,
        vocabulary_usage: true,
        compressed_frames: true,
        data_version: 0,
        oldest_data_version: 0,
    });
    let (send, read) = tokio::join!(send_message(&mut client, hello), async {
        let message: Message = read_message(&mut server).await.expect("read");
        message
    });
    send.expect("send");
    match read {
        Message::Hello(h) => {
            assert_eq!(h.device_uuid, "device-1");
            assert_eq!(h.device_name, "Device One");
        }
        other => panic!("wrong message: {other:?}"),
    }
}

#[tokio::test]
async fn oversized_and_partial_frames_are_rejected_before_decode() {
    crate::legal_consent::enable_test_consent();
    use super::protocol::{read_message, MAX_MESSAGE_BYTES};
    use tokio::io::AsyncWriteExt;
    let (mut writer, mut reader) = tokio::io::duplex(128);
    let oversized = (MAX_MESSAGE_BYTES + 1).to_be_bytes();
    writer.write_all(&oversized).await.expect("prefix");
    drop(writer);
    assert!(read_message(&mut reader).await.is_err());

    let (mut writer, mut reader) = tokio::io::duplex(128);
    writer
        .write_all(&10u32.to_be_bytes())
        .await
        .expect("prefix");
    writer.write_all(b"short").await.expect("partial body");
    drop(writer);
    assert!(read_message(&mut reader).await.is_err());
}

#[tokio::test]
async fn stalled_tls_handshake_times_out() {
    use super::transport;
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let addr = listener.local_addr().expect("addr");
    let client = tokio::spawn(async move { tokio::net::TcpStream::connect(addr).await });
    let (tcp, _) = listener.accept().await.expect("accept");
    let server_identity = super::identity::generate_for_tests();
    let acceptor = tokio_rustls::TlsAcceptor::from(
        transport::server_config(
            server_identity.cert_der().clone(),
            server_identity.tls_key(),
        )
        .expect("server config"),
    );
    let result =
        transport::accept_with_timeout(&acceptor, tcp, std::time::Duration::from_millis(20)).await;
    assert!(
        result.is_err(),
        "a client that sends no ClientHello must time out"
    );
    let _ = client.await;
}

#[tokio::test]
async fn pairing_succeeds_with_matching_code_and_fails_with_wrong_code() {
    crate::legal_consent::enable_test_consent();
    use super::pairing::{self, IdentityExchange};
    use super::protocol::{read_message, send_message};

    let identity_a = IdentityExchange {
        device_uuid: uuid("aaaa"),
        device_name: "A".to_string(),
        cert_der: vec![1, 2, 3],
        app_version: Some("test".into()),
        sync_port: Some(50001),
        pairing_id: Some(uuid::Uuid::new_v4().to_string()),
        data_version: 0,
        oldest_data_version: 0,
    };
    let identity_b = IdentityExchange {
        device_uuid: uuid("bbbb"),
        device_name: "B".to_string(),
        cert_der: vec![4, 5, 6],
        app_version: Some("test".into()),
        sync_port: Some(50002),
        pairing_id: None,
        data_version: 0,
        oldest_data_version: 0,
    };
    let identity_b_for_second = identity_b.clone();
    let code = pairing::generate_pairing_code();
    assert_eq!(code.len(), 6);

    let (mut a, mut b) = tokio::io::duplex(64 * 1024);
    let (state_a, msg_a) = pairing::initiator_start(&code);
    let code_b = code.clone();
    let expected_uuid = identity_b.device_uuid.clone();
    let expected_uuid_for_initiator = expected_uuid.clone();
    let id_a = identity_a.clone();
    let (initiator, responder) = tokio::join!(
        async move {
            send_message(
                &mut a,
                Message::PairRequest {
                    device_uuid: id_a.device_uuid.clone(),
                    device_name: id_a.device_name.clone(),
                    protocol: super::protocol::PROTOCOL_VERSION,
                    spake_msg: msg_a,
                },
            )
            .await
            .expect("send request");
            let responder_msg = match read_message(&mut a).await.expect("accept") {
                Message::PairAccept { spake_msg } => spake_msg,
                other => panic!("expected accept, got {other:?}"),
            };
            let cipher = pairing::initiator_cipher(state_a, &responder_msg).expect("cipher");
            pairing::initiator_exchange(&mut a, &cipher, &id_a, &expected_uuid_for_initiator).await
        },
        async move {
            let request = read_message(&mut b).await.expect("request");
            let Message::PairRequest {
                spake_msg,
                device_uuid,
                ..
            } = request
            else {
                panic!("expected pair request");
            };
            let (msg_b, cipher) = pairing::responder_start(&code_b, &spake_msg).expect("start");
            let outcome =
                pairing::responder_exchange(&mut b, &cipher, msg_b, &identity_b, &device_uuid)
                    .await?;
            send_message(&mut b, Message::PairComplete).await?;
            Ok::<_, anyhow::Error>(outcome)
        },
    );
    let peer_from_a = initiator.expect("initiator outcome");
    let peer_from_b = responder.expect("responder outcome");
    assert_eq!(peer_from_a.device_uuid, expected_uuid);
    assert_eq!(peer_from_a.cert_der, vec![4, 5, 6]);
    assert_eq!(peer_from_a.sync_port, Some(50002));
    assert_eq!(peer_from_a.pairing_id, identity_a.pairing_id);
    assert_eq!(peer_from_b.pairing_id, identity_a.pairing_id);

    let identity_a2 = IdentityExchange {
        cert_der: vec![7],
        ..identity_a
    };
    let identity_b2 = IdentityExchange {
        cert_der: vec![8],
        ..identity_b_for_second
    };
    let expected_uuid2 = identity_b2.device_uuid.clone();
    let (mut a2, mut b2) = tokio::io::duplex(64 * 1024);
    let (state_a2, msg_a2) = pairing::initiator_start("111111");
    let (initiator, responder) = tokio::join!(
        async move {
            send_message(
                &mut a2,
                Message::PairRequest {
                    device_uuid: identity_a2.device_uuid.clone(),
                    device_name: identity_a2.device_name.clone(),
                    protocol: super::protocol::PROTOCOL_VERSION,
                    spake_msg: msg_a2,
                },
            )
            .await
            .expect("send");
            let responder_msg = match read_message(&mut a2).await.expect("accept") {
                Message::PairAccept { spake_msg } => spake_msg,
                other => panic!("expected accept, got {other:?}"),
            };
            let cipher = pairing::initiator_cipher(state_a2, &responder_msg).expect("cipher");
            pairing::initiator_exchange(&mut a2, &cipher, &identity_a2, &expected_uuid2).await
        },
        async move {
            let request = read_message(&mut b2).await.expect("request");
            let Message::PairRequest {
                spake_msg,
                device_uuid,
                ..
            } = request
            else {
                panic!("expected pair request");
            };
            let (msg_b, cipher) = pairing::responder_start("999999", &spake_msg).expect("start");
            pairing::responder_exchange(&mut b2, &cipher, msg_b, &identity_b2, &device_uuid).await
        },
    );
    assert!(initiator.is_err(), "initiator must fail on code mismatch");
    assert!(responder.is_err(), "responder must fail on code mismatch");
}

pub(super) fn pair_test_dbs(a: &DbHandle, b: &DbHandle, a_uuid: &str, b_uuid: &str) {
    {
        let conn = a.lock().expect("lock");
        sync_store::upsert_peer(&conn, b_uuid, "B", "fp-b").expect("upsert a->b");
    }
    {
        let conn = b.lock().expect("lock");
        sync_store::upsert_peer(&conn, a_uuid, "A", "fp-a").expect("upsert b->a");
    }
}

#[test]
fn sub_apps_sync_as_their_own_table_with_assignment_and_deletes() {
    let a = test_db(&uuid("sa-a"));
    let b = test_db(&uuid("sa-b"));
    let sub_app = db::create_sub_app(
        &a,
        db::NewSubApp {
            executable: "discord",
            app_name: Some("Discord"),
            label: "Acme",
            icon: Some("chat"),
            title_pattern: "Acme",
            match_mode: db::TitleMatchMode::Contains,
        },
    )
    .expect("sub-app");

    exchange(&a, &b);
    {
        let conn_b = b.lock().expect("lock");
        let (label, icon, uuid_b, context): (String, Option<String>, String, Option<i64>) = conn_b
            .query_row(
                "SELECT label, icon, uuid, context_id FROM context_sub_apps",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .expect("synced sub-app");
        assert_eq!((label.as_str(), icon.as_deref()), ("Acme", Some("chat")));
        assert_eq!(uuid_b, sub_app.uuid, "identity survives sync");
        assert_eq!(context, None);
    }

    let ctx = db::insert_context_returning(&a, "Work", None, None, None, None, false).expect("ctx");
    db::assign_sub_app(&a, sub_app.id, Some(ctx.id)).expect("assign");
    exchange(&a, &b);
    {
        let conn_b = b.lock().expect("lock");
        let assigned_to: String = conn_b
            .query_row(
                "SELECT c.name FROM context_sub_apps s JOIN contexts c ON c.id = s.context_id",
                [],
                |r| r.get(0),
            )
            .expect("assigned on b");
        assert_eq!(assigned_to, "Work");
    }

    db::delete_sub_app(&a, sub_app.id).expect("delete");
    exchange(&a, &b);
    let conn_b = b.lock().expect("lock");
    assert_eq!(count(&conn_b, "SELECT COUNT(*) FROM context_sub_apps"), 0);
}
