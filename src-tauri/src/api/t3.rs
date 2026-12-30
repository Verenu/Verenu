use crate::system::{
    t3_dictionary,
    t3_skills::{self, Catalog, Skill},
};
use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, Url};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, time::Duration};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    tungstenite::{protocol::WebSocketConfig, Message},
    MaybeTlsStream, WebSocketStream,
};

const MAX_RESPONSE: usize = 4 * 1024 * 1024;
/// `server.getConfig` repeats every provider's skills and commands for up to 16
/// recent workspaces, which passes 4 MiB on a machine with a large skill set.
const MAX_CONFIG: usize = 32 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
pub const READ_SCOPE: &str = "orchestration:read";
pub const SETTINGS_SCOPE: &str = "settings:write";

pub struct PairingTarget {
    pub base_url: Url,
    pub credential: String,
}

pub fn parse_pairing_link(input: &str) -> Result<PairingTarget, String> {
    if input.len() > 8_192 {
        return Err("The pairing link is too long.".into());
    }
    let mut url = Url::parse(input.trim()).map_err(|_| "Paste a complete T3 Code pairing link.")?;
    if let Some(inner) = app_link_target(&url) {
        url = Url::parse(&inner).map_err(|_| "Paste a complete T3 Code pairing link.")?;
    }
    let params: Vec<_> = url
        .query_pairs()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let fragments: Vec<_> = url
        .fragment()
        .map(|fragment| reqwest::Url::parse(&format!("https://placeholder.invalid/?{fragment}")))
        .transpose()
        .map_err(|_| "Invalid pairing link.")?
        .map(|fragment| {
            fragment
                .query_pairs()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let token = fragments
        .iter()
        .chain(&params)
        .find(|(key, _)| key == "token")
        .map(|(_, value)| value.trim().to_string())
        .filter(|token| !token.is_empty() && token.len() <= 4_096)
        .ok_or("This link has no pairing token. Create a fresh link in T3 Code.")?;
    if let Some((_, host)) = params.iter().find(|(key, _)| key == "host") {
        let host = host.trim_start_matches('/');
        url = Url::parse(&if host.contains("://") {
            host.to_string()
        } else {
            format!("https://{host}")
        })
        .map_err(|_| "Invalid T3 environment address.")?;
    }
    if matches!(url.scheme(), "ws" | "wss") {
        let scheme = if url.scheme() == "ws" {
            "http"
        } else {
            "https"
        };
        url.set_scheme(scheme)
            .map_err(|_| "Invalid pairing link.")?;
    }
    validate_base_url(&url)?;
    url.set_path("/");
    url.set_query(None);
    url.set_fragment(None);
    Ok(PairingTarget {
        base_url: url,
        credential: token,
    })
}

/// The pairing URL inside a `t3code://pair?pairingUrl=…` app link, which T3 prints
/// next to the web link. Other release channels use `t3code-<channel>:`.
fn app_link_target(url: &Url) -> Option<String> {
    let channel = url.scheme().strip_prefix("t3code")?;
    let known = channel.is_empty()
        || channel
            .strip_prefix('-')
            .is_some_and(|name| !name.is_empty() && name.bytes().all(|c| c.is_ascii_lowercase()));
    if !known || url.host_str() != Some("pair") || !matches!(url.path(), "" | "/") {
        return None;
    }
    url.query_pairs()
        .find(|(key, _)| key == "pairingUrl")
        .map(|(_, value)| value.trim().to_string())
}

/// T3 advertises `http://100.x` pairing links for Tailscale and other VPNs.
fn is_vpn_address(host: &str) -> bool {
    host.parse::<std::net::Ipv4Addr>()
        .is_ok_and(|ip| ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64)
}

pub fn validate_base_url(url: &Url) -> Result<(), String> {
    let local = url
        .host_str()
        .is_some_and(|host| super::custom::is_local_host(host) || is_vpn_address(host));
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(
            "Use an HTTP or HTTPS pairing link without username/password credentials.".into(),
        );
    }
    if url.scheme() == "http" && !local {
        return Err(
            "Public T3 addresses require HTTPS. Localhost, private LAN and Tailscale addresses can use HTTP."
                .into(),
        );
    }
    Ok(())
}

fn client() -> Result<Client, String> {
    super::client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Could not prepare the T3 connection.".into())
}

async fn bounded_json(mut response: reqwest::Response) -> Result<Value, String> {
    if matches!(response.status().as_u16(), 401 | 403) {
        return Err(
            "T3 pairing expired or lacks permission. Reconnect with a fresh pairing link.".into(),
        );
    }
    if !response.status().is_success() {
        return Err(
            "T3 could not complete the request. Check its connection and try again.".into(),
        );
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Could not read the T3 response.")?
    {
        if bytes.len() + chunk.len() > MAX_RESPONSE {
            return Err("The T3 skill response exceeds the supported size.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "T3 returned an unsupported response.".into())
}

pub async fn descriptor(base: &Url) -> Result<Value, String> {
    let _consent = crate::legal_consent::network_permit().await.map_err(|e| e.to_string())?;
    validate_base_url(base)?;
    let result = bounded_json(
        client()?
            .get(
                base.join(".well-known/t3/environment")
                    .map_err(|_| "Invalid T3 address.")?,
            )
            .send()
            .await
            .map_err(|_| "Cannot reach T3. Check that its pairing address is reachable.")?,
    )
    .await?;
    let version = result
        .get("serverVersion")
        .and_then(Value::as_str)
        .ok_or("T3 did not report its version.")?;
    if !t3_skills::supported_version(version) {
        return Err(format!(
            "Requires T3 Code {} or newer.",
            t3_skills::MIN_T3_VERSION
        ));
    }
    if result
        .get("orchestrationProtocolVersion")
        .and_then(Value::as_u64)
        != Some(2)
    {
        return Err(
            "This T3 protocol version is not supported. Update Verenu before pairing.".into(),
        );
    }
    Ok(result)
}

pub struct Exchange {
    pub token: String,
    pub expires_in: u64,
    pub scopes: Vec<String>,
}

pub async fn exchange(target: &PairingTarget) -> Result<Exchange, String> {
    let _consent = crate::legal_consent::network_permit().await.map_err(|e| e.to_string())?;
    let result = bounded_json(
        client()?
            .post(
                target
                    .base_url
                    .join("oauth/token")
                    .map_err(|_| "Invalid T3 address.")?,
            )
            .form(&[
                (
                    "grant_type",
                    "urn:ietf:params:oauth:grant-type:token-exchange",
                ),
                ("subject_token", target.credential.as_str()),
                (
                    "subject_token_type",
                    "urn:t3:params:oauth:token-type:environment-bootstrap",
                ),
                (
                    "requested_token_type",
                    "urn:ietf:params:oauth:token-type:access_token",
                ),
                ("scope", &format!("{READ_SCOPE} {SETTINGS_SCOPE}")),
                ("client_label", "Verenu skill integration"),
                ("client_device_type", "desktop"),
            ])
            .send()
            .await
            .map_err(|_| "Cannot exchange the T3 pairing link.")?,
    )
    .await?;
    if result.get("token_type").and_then(Value::as_str) != Some("Bearer") {
        return Err("This T3 connection requires an unsupported authentication method.".into());
    }
    let token = result
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|token| token.len() <= 8_192)
        .ok_or("T3 did not issue a credential.")?
        .to_string();
    let expires = result
        .get("expires_in")
        .and_then(Value::as_u64)
        .ok_or("T3 did not report credential expiry.")?;
    let scopes = result
        .get("scope")
        .and_then(Value::as_str)
        .map(|scope| scope.split_whitespace().map(str::to_string).collect())
        .unwrap_or_else(|| vec![READ_SCOPE.to_string()]);
    Ok(Exchange {
        token,
        expires_in: expires,
        scopes,
    })
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn open_socket(base: &Url, token: &str, failure: &str) -> Result<Socket, String> {
    let ticket = bounded_json(
        client()?
            .post(
                base.join("api/auth/websocket-ticket/rpc")
                    .map_err(|_| "Invalid T3 address.")?,
            )
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| "Cannot authenticate the T3 connection.")?,
    )
    .await?;
    let mut url = base.join("ws").map_err(|_| "Invalid T3 address.")?;
    url.set_scheme(if base.scheme() == "https" { "wss" } else { "ws" })
        .map_err(|_| "Invalid T3 address.")?;
    url.query_pairs_mut().append_pair(
        "wsTicket",
        ticket
            .get("ticket")
            .and_then(Value::as_str)
            .ok_or("T3 did not issue a connection ticket.")?,
    );
    url.query_pairs_mut()
        .append_pair("orchestrationProtocol", "2");
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_CONFIG))
        .max_frame_size(Some(MAX_CONFIG));
    let (socket, _) = tokio_tungstenite::connect_async_with_config(url.as_str(), Some(config), false)
        .await
        .map_err(|_| failure.to_string())?;
    Ok(socket)
}

/// Sends one RPC request and returns its success value. `failure` is the
/// message shown when T3 answers with anything other than success.
async fn call(
    socket: &mut Socket,
    id: &str,
    method: &str,
    payload: Value,
    failure: &str,
) -> Result<Value, String> {
    socket
        .send(Message::Text(
            json!({"_tag":"Request","id":id,"tag":method,"payload":payload,"headers":[]})
                .to_string()
                .into(),
        ))
        .await
        .map_err(|_| "Could not send the T3 request.")?;
    loop {
        let message = socket
            .next()
            .await
            .ok_or("T3 closed the connection.")?
            .map_err(|_| "T3 interrupted the request.")?;
        let Message::Text(text) = message else {
            continue;
        };
        let response: Value =
            serde_json::from_str(&text).map_err(|_| "T3 returned unsupported RPC data.")?;
        if response.get("_tag").and_then(Value::as_str) == Some("Ping") {
            socket
                .send(Message::Text(json!({"_tag":"Pong"}).to_string().into()))
                .await
                .map_err(|_| "T3 connection interrupted.")?;
            continue;
        }
        if response.get("_tag").and_then(Value::as_str) == Some("Defect") {
            return Err(failure.to_string());
        }
        if response.get("requestId").and_then(Value::as_str) != Some(id) {
            continue;
        }
        if response.pointer("/exit/_tag").and_then(Value::as_str) != Some("Success") {
            return Err(failure.to_string());
        }
        return Ok(response.pointer("/exit/value").cloned().unwrap_or(Value::Null));
    }
}

pub async fn fetch_catalogs(
    base: &Url,
    token: &str,
    environment_id: &str,
    refresh: bool,
) -> Result<Vec<Catalog>, String> {
    let _consent = crate::legal_consent::network_permit().await.map_err(|e| e.to_string())?;
    tokio::time::timeout(TIMEOUT * 2, async {
        let mut socket = open_socket(base, token, "Could not open the T3 skill connection. Check the T3 version and pairing address.").await?;
        let failure = "T3 could not read skill metadata. Check provider availability and pairing permissions.";
        if refresh {
            // T3 answers after it has probed every provider CLI. One slow or
            // broken provider must not hide the catalogs T3 already holds.
            let _ = tokio::time::timeout(
                TIMEOUT,
                call(&mut socket, "1", "server.refreshProviders", json!({"omitProviders": true}), failure),
            )
            .await;
        }
        let config = call(&mut socket, "2", "server.getConfig", json!({}), failure).await?;
        let _ = socket.close(None).await;
        parse_catalogs(&config, environment_id)
    }).await.map_err(|_| "T3 skill pull timed out. Your previous catalog is retained.".to_string())?
}

pub struct DictionarySync {
    pub synced_terms: Vec<String>,
    pub synced_entries: Vec<t3_dictionary::Entry>,
    pub skipped: usize,
}

fn shared_dictionary(settings: &Value) -> Result<Vec<t3_dictionary::Entry>, String> {
    let value = settings
        .get("speechProjectCustomWords")
        .ok_or("This T3 version has no shared dictionary. Update T3 Code to share your dictionary.")?;
    serde_json::from_value(value.clone()).map_err(|_| "T3 returned an unsupported dictionary.".into())
}

fn recovered_dictionary_ownership(
    existing: &[t3_dictionary::Entry],
    _previously_synced: &[String],
    previous_entries: &[t3_dictionary::Entry],
    pending: &[t3_dictionary::Entry],
) -> Vec<String> {
    // A legacy name alone cannot prove that T3 has not changed the entry.
    let mut owned: Vec<String> = Vec::new();
    for entry in previous_entries.iter().chain(pending) {
        if existing.contains(entry) && !owned.iter().any(|term| term.eq_ignore_ascii_case(&entry.term)) {
            owned.push(entry.term.clone());
        }
    }
    owned
}

fn dictionary_recovery_entries(
    existing: &[t3_dictionary::Entry],
    owned: &[String],
    merged: &t3_dictionary::Merge,
) -> Vec<t3_dictionary::Entry> {
    let mut recovery: Vec<_> = existing.iter()
        .filter(|entry| owned.iter().any(|term| term.eq_ignore_ascii_case(&entry.term)))
        .cloned().collect();
    for entry in merged.entries.iter().filter(|entry| merged.synced_terms.contains(&entry.term)) {
        if !recovery.contains(entry) {
            recovery.push(entry.clone());
        }
    }
    recovery
}

/// Writes Verenu's vocabulary into T3's shared dictionary, keeping every entry
/// that Verenu did not write earlier. T3 is only updated when the merged list
/// differs from what it already has.
pub async fn sync_dictionary(
    base: &Url,
    token: &str,
    previously_synced: &[String],
    previous_entries: &[t3_dictionary::Entry],
    pending: &[t3_dictionary::Entry],
    wanted: &[t3_dictionary::Entry],
    prepare: impl FnOnce(&[t3_dictionary::Entry]) -> Result<(), String>,
) -> Result<DictionarySync, String> {
    let _consent = crate::legal_consent::network_permit().await.map_err(|e| e.to_string())?;
    tokio::time::timeout(TIMEOUT, async {
        let mut socket = open_socket(base, token, "Could not open the T3 connection. Check the T3 version and pairing address.").await?;
        let settings = call(&mut socket, "1", "server.getSettings", json!({}), "T3 could not read its settings. Reconnect with a fresh pairing link.").await?;
        let existing = shared_dictionary(&settings)?;
        let owned = recovered_dictionary_ownership(&existing, previously_synced, previous_entries, pending);
        let merged = t3_dictionary::merge(&existing, &owned, wanted);
        if merged.entries != existing {
            // Persist the exact intended entries before the remote write. If
            // the process stops after T3 accepts it, the next run can recover
            // ownership without treating a different T3 entry as ours.
            let recovery = dictionary_recovery_entries(&existing, &owned, &merged);
            prepare(&recovery)?;
            call(
                &mut socket,
                "2",
                "server.updateSettings",
                json!({"patch": {"speechProjectCustomWords": merged.entries}}),
                "T3 refused the dictionary update. Reconnect with a pairing link that allows settings changes.",
            )
            .await?;
        }
        let _ = socket.close(None).await;
        let synced_entries = merged.entries.iter()
            .filter(|entry| merged.synced_terms.contains(&entry.term))
            .cloned().collect();
        Ok(DictionarySync {
            synced_terms: merged.synced_terms,
            synced_entries,
            skipped: merged.skipped,
        })
    }).await.map_err(|_| "Sharing your dictionary with T3 timed out. It will retry.".to_string())?
}

/// Skills T3 hides from every agent on this environment. A project can turn one
/// back on, and Verenu's list spans projects, so that skill stays available.
fn disabled_skills(settings: Option<&Value>) -> HashSet<String> {
    let Some(settings) = settings else {
        return HashSet::new();
    };
    let mut disabled: HashSet<String> = settings
        .get("disabledSkills")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_ascii_lowercase))
        .collect();
    let projects = settings
        .get("projectSettingsOverrides")
        .and_then(Value::as_object);
    for project in projects.into_iter().flat_map(|projects| projects.values()) {
        let switches = project.get("disabledSkills").and_then(Value::as_object);
        for (name, off) in switches.into_iter().flatten() {
            if off.as_bool() == Some(false) {
                disabled.remove(&name.to_ascii_lowercase());
            }
        }
    }
    disabled
}

fn bounded_text(value: Option<&Value>, max: usize) -> Option<String> {
    let text = value?.as_str()?;
    Some(text[..text.floor_char_boundary(max)].to_string())
}

pub fn parse_catalogs(config: &Value, environment_id: &str) -> Result<Vec<Catalog>, String> {
    let providers = config
        .get("providers")
        .and_then(Value::as_array)
        .ok_or("This T3 version does not expose provider skills.")?;
    if providers.len() > 64 {
        return Err("Too many T3 providers.".into());
    }
    let disabled = disabled_skills(config.get("settings"));
    let mut catalogs = Vec::new();
    let mut rejected = false;
    for provider in providers {
        if provider.get("enabled").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let Some(instance) = provider.get("instanceId").and_then(Value::as_str) else {
            continue;
        };
        let label = provider
            .get("displayName")
            .or_else(|| provider.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(instance);
        let mut scopes = vec![(
            config.get("cwd").and_then(Value::as_str).unwrap_or(""),
            provider.get("skills"),
        )];
        if let Some(workspaces) = provider.get("workspaceSnapshots").and_then(Value::as_array) {
            if workspaces.len() > 128 {
                return Err("Too many T3 workspaces.".into());
            }
            scopes.extend(workspaces.iter().filter_map(|workspace| {
                Some((workspace.get("cwd")?.as_str()?, workspace.get("skills")))
            }));
        }
        let mut seen_scopes = HashSet::new();
        for (cwd, skills) in scopes.into_iter().rev() {
            let Some(skills) = skills.and_then(Value::as_array) else {
                continue;
            };
            if !seen_scopes.insert(cwd) {
                continue;
            }
            if skills.len() > t3_skills::MAX_SKILLS {
                return Err("The T3 catalog contains too many skills.".into());
            }
            let mut seen = HashSet::new();
            let skills: Vec<Skill> = skills
                .iter()
                .filter(|skill| {
                    skill.get("enabled").and_then(Value::as_bool) == Some(true)
                        && skill.get("userInvocable").and_then(Value::as_bool) != Some(false)
                })
                .filter_map(|skill| {
                    let name = skill.get("name")?.as_str()?.to_string();
                    let key = name.to_ascii_lowercase();
                    if !t3_skills::valid_name(&name)
                        || disabled.contains(&key)
                        || !seen.insert(key)
                    {
                        return None;
                    }
                    Some(Skill {
                        name,
                        display_name: bounded_text(skill.get("displayName"), 256),
                        description: bounded_text(
                            skill.get("shortDescription").or_else(|| skill.get("description")),
                            2_000,
                        ),
                    })
                })
                .collect();
            let id = format!("{:x}", Sha256::digest(format!("{instance}\0{cwd}")));
            let revision = format!(
                "{:x}",
                Sha256::digest(
                    serde_json::to_vec(&skills).map_err(|_| "Cannot read skill metadata.")?
                )
            );
            let catalog = Catalog {
                id,
                label: format!("{label} · {}", if cwd.is_empty() { "Default" } else { cwd }),
                environment_id: environment_id.to_string(),
                provider_instance_id: instance.to_string(),
                workspace_id: if cwd.is_empty() {
                    "default".into()
                } else {
                    cwd.to_string()
                },
                revision,
                skills,
            };
            if t3_skills::valid_catalog(&catalog) {
                catalogs.push(catalog);
            } else {
                rejected = true;
            }
        }
    }
    if catalogs.is_empty() && rejected {
        return Err("T3 returned invalid skill metadata.".into());
    }
    Ok(catalogs)
}

#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod tests;
