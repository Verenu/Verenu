//! Links two devices through one that both are paired with.
//!
//! The device in the middle tells each of its devices which others it knows, passes on a
//! request from one to the other, and after a yes from both it gives each the fingerprint of
//! the other's certificate. That it names the right one is what both trust it for. From then on
//! they are a pair like any other: nothing syncs before a direct connection has shown that the
//! other side holds the key of that certificate.
//!
//! Everything travels in short letters over the encrypted links between paired devices. A
//! letter waits in the database until the other device confirms it, so nobody has to be online
//! at the same moment. There is one letter for each pair of reader and subject, and a newer one
//! takes the place of an older one.

use std::net::{IpAddr, SocketAddr};

use anyhow::{anyhow, ensure, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{engine, names, store as sync_store};

/// The first data version of `compat` that reads letters.
pub const SINCE: u32 = 3;
/// How long a request counts, from the first tap to the first direct connection.
pub const LIFE_MS: i64 = 7 * 86_400_000;
/// Bytes read from one message with letters.
pub const MOST_BYTES: usize = 16 << 10;
/// Letters in one message.
const MOST_LETTERS: usize = 8;
/// Requests that wait on the device in the middle, and those of one device.
const MOST_REQUESTS: i64 = 32;
const MOST_FROM_ONE: i64 = 8;
/// Finished requests that the device in the middle remembers.
const MOST_OVER: i64 = 256;
/// Devices that one device tells about.
const MOST_KNOWN: usize = 32;
/// Addresses passed on for a device.
const MOST_PLACES: usize = 8;

/// Why a request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// The other person said no.
    Declined,
    /// The one who asked took it back.
    Withdrawn,
    /// The device in the middle has no such request, or does not know one of the two any more.
    Gone,
    /// Too many requests wait there.
    Full,
}

/// `who` is always the third device, seen from the reader and the writer. `id` belongs to one
/// request and is used once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Letter {
    // From the device in the middle.
    /// All devices that can be asked for, as pairs of ID and name.
    Known(Vec<(String, String)>),
    /// `who` would like to link. `left` is a time here and the milliseconds until then on the way.
    Asks { who: String, name: String, id: String, left: i64 },
    /// Both said yes. `pair` names the new pair, and `key` is a fingerprint.
    Linked { who: String, name: String, id: String, pair: String, key: String, at: Vec<SocketAddr> },
    Over { who: String, id: String, why: End },
    // To the device in the middle.
    Ask { who: String, id: String, left: i64 },
    Answer { who: String, id: String, yes: bool },
    Cancel { who: String, id: String },
}

impl Letter {
    /// What a newer letter replaces. The list is about nobody.
    fn about(&self) -> &str {
        match self {
            Self::Known(_) => "",
            Self::Asks { who, .. } | Self::Linked { who, .. } | Self::Over { who, .. } | Self::Ask { who, .. } | Self::Answer { who, .. } | Self::Cancel { who, .. } => who,
        }
    }
}

/// Everything that hangs on the pair with one device.
const FORGET: &str = "DELETE FROM sync_letters WHERE device_uuid=?1 OR about=?1;
    DELETE FROM sync_requests WHERE asker=?1 OR target=?1;
    DELETE FROM sync_links WHERE via=?1;
    DELETE FROM sync_suggested WHERE via=?1;
    DELETE FROM sync_introduced WHERE device_uuid=?1;
    DELETE FROM sync_told WHERE device_uuid=?1;";

/// For a device that is paired anew. Removing one does the same by itself.
pub fn forget(conn: &Connection, device: &str) -> Result<()> {
    for statement in FORGET.split_terminator(';') { conn.execute(statement, [device])?; }
    Ok(())
}

pub fn ensure_schema(conn: &Connection) -> rusqlite::Result<()> {
    // sync_requests is kept by the device in the middle, sync_links by the two others.
    let gone = FORGET.replace("?1", "OLD.device_uuid");
    conn.execute_batch(&format!("
        CREATE TABLE IF NOT EXISTS sync_letters (device_uuid TEXT NOT NULL, about TEXT NOT NULL, body TEXT NOT NULL, PRIMARY KEY(device_uuid, about)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS sync_requests (asker TEXT NOT NULL, target TEXT NOT NULL, id TEXT NOT NULL, until_ms INTEGER NOT NULL, PRIMARY KEY(asker, target)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS sync_requests_over (id TEXT PRIMARY KEY, until_ms INTEGER NOT NULL) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS sync_links (device_uuid TEXT PRIMARY KEY, via TEXT NOT NULL, name TEXT NOT NULL, id TEXT NOT NULL, state TEXT NOT NULL, until_ms INTEGER NOT NULL) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS sync_suggested (via TEXT NOT NULL, device_uuid TEXT NOT NULL, name TEXT NOT NULL, PRIMARY KEY(via, device_uuid)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS sync_unwanted (device_uuid TEXT PRIMARY KEY) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS sync_introduced (device_uuid TEXT PRIMARY KEY, via TEXT NOT NULL, via_name TEXT NOT NULL, until_ms INTEGER NOT NULL) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS sync_told (device_uuid TEXT PRIMARY KEY, version INTEGER NOT NULL, print INTEGER) WITHOUT ROWID;
        CREATE TRIGGER IF NOT EXISTS sync_introductions_remove AFTER DELETE ON sync_peers BEGIN {gone} END;
        CREATE TRIGGER IF NOT EXISTS sync_introductions_replace AFTER UPDATE OF cert_fp ON sync_peers WHEN OLD.cert_fp <> NEW.cert_fp BEGIN {gone} END;"))
}

/// Something for the app to do after letters were read.
#[derive(Debug, Default, PartialEq)]
pub struct News {
    /// New pairs, and where the other device was seen.
    pub linked: Vec<(String, Vec<SocketAddr>)>,
    /// Names of a device that would like to link and of the one that passed it on.
    pub asked: Option<(String, String)>,
}

fn is_uuid(text: &str) -> bool { uuid::Uuid::parse_str(text).is_ok_and(|uuid| uuid.to_string() == text) }
fn is_fingerprint(text: &str) -> bool { text.len() == 64 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) }
fn new_id() -> String { uuid::Uuid::new_v4().to_string() }

/// A clock that was set back does not make a request last longer.
fn is_open(until: i64, now: i64) -> bool { (now..=now + LIFE_MS + 86_400_000).contains(&until) }

fn print_of(body: &str) -> u32 { u32::from_le_bytes(Sha256::digest(body)[..4].try_into().expect("four bytes")) }

fn name_of(conn: &Connection, device: &str) -> Result<Option<String>> {
    Ok(sync_store::get_peer(conn, device)?.map(|peer| names::tidy(&peer.name)).map(|name| if name.is_empty() { "Paired device".into() } else { name }))
}

/// Notes the other device's data version when it says it.
pub fn note_version(conn: &Connection, peer: &str, version: u32) -> Result<()> {
    conn.execute("INSERT INTO sync_told(device_uuid, version) SELECT device_uuid, ?2 FROM sync_peers WHERE device_uuid=?1 ON CONFLICT DO UPDATE SET version=excluded.version WHERE version<>excluded.version", params![peer, version])?;
    Ok(())
}

/// The data version a device last said it has.
pub fn version_of(conn: &Connection, peer: &str) -> Result<Option<u32>> {
    Ok(conn.query_row("SELECT version FROM sync_told WHERE device_uuid=?1", [peer], |r| r.get(0)).optional()?)
}

/// The other device lost data and may have forgotten what it was told.
pub fn tell_again(conn: &Connection, peer: &str) -> Result<()> {
    conn.execute("UPDATE sync_told SET print=NULL WHERE device_uuid=?1", [peer])?;
    Ok(())
}

/// The devices that `reader` can be linked with through this one: only pairs of its own, and not
/// one that it was introduced to and has never met.
fn known_to(conn: &Connection, reader: &str) -> Result<Vec<(String, String)>> {
    let mut known = Vec::new();
    for peer in sync_store::list_peers(conn)? {
        if peer.device_uuid == reader || known.len() == MOST_KNOWN || !is_reachable(conn, &peer.device_uuid)? { continue; }
        known.push((peer.device_uuid, names::tidy(&peer.name)));
    }
    Ok(known)
}

/// Whether this device can pass letters to a device and vouch for it.
fn is_reachable(conn: &Connection, device: &str) -> Result<bool> {
    Ok(conn.query_row("SELECT EXISTS(SELECT 1 FROM sync_peers JOIN sync_told USING(device_uuid) WHERE device_uuid=?1 AND version>=?2) AND NOT EXISTS(SELECT 1 FROM sync_introduced WHERE device_uuid=?1)",
        params![device, SINCE], |r| r.get(0))?)
}

fn write(conn: &Connection, reader: &str, letter: &Letter) -> Result<()> {
    conn.execute("INSERT INTO sync_letters(device_uuid, about, body) SELECT device_uuid, ?2, ?3 FROM sync_peers WHERE device_uuid=?1 ON CONFLICT DO UPDATE SET body=excluded.body",
        params![reader, letter.about(), serde_json::to_string(letter)?])?;
    Ok(())
}

/// The letters that wait for a device.
pub struct Mail(Vec<(u32, Letter)>);

impl Mail {
    pub fn collect(conn: &Connection, reader: &str, now: i64) -> Result<Self> {
        let mut mail = Vec::new();
        let told: Option<(u32, Option<u32>)> = conn.query_row("SELECT version, print FROM sync_told WHERE device_uuid=?1", [reader], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let Some((version, told)) = told else { return Ok(Self(mail)) };
        if version < SINCE { return Ok(Self(mail)); }
        let known = Letter::Known(known_to(conn, reader)?);
        let print = print_of(&serde_json::to_string(&known)?);
        let nobody = print_of(&serde_json::to_string(&Letter::Known(Vec::new()))?);
        if told.unwrap_or(nobody) != print { mail.push((print, known)); }
        let bodies = conn.prepare("SELECT body FROM sync_letters WHERE device_uuid=?1")?.query_map([reader], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for body in bodies {
            if mail.len() == MOST_LETTERS { break; }
            let mut letter: Letter = serde_json::from_str(&body)?;
            if let Letter::Asks { left, .. } | Letter::Ask { left, .. } = &mut letter {
                if !is_open(*left, now) { continue; }
                *left -= now;
            }
            mail.push((print_of(&body), letter));
        }
        Ok(Self(mail))
    }

    pub fn is_empty(&self) -> bool { self.0.is_empty() }

    /// `places` says where a device was seen.
    pub fn pack(mut self, places: impl Fn(&str) -> Vec<SocketAddr>) -> Result<Vec<u8>> {
        for (_, letter) in &mut self.0 {
            if let Letter::Linked { who, at, .. } = letter { *at = places(who).into_iter().filter(is_useful).take(MOST_PLACES).collect(); }
        }
        Ok(serde_json::to_vec(&self.0)?)
    }
}

fn is_useful(place: &SocketAddr) -> bool {
    let IpAddr::V4(ip) = place.ip() else { return false };
    place.port() != 0 && !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() && !ip.is_multicast() && !ip.is_broadcast()
}

/// The other device has read these.
pub fn delivered(conn: &Connection, reader: &str, prints: &[u8]) -> Result<()> {
    let prints: Vec<u32> = prints.as_chunks::<4>().0.iter().map(|print| u32::from_le_bytes(*print)).collect();
    let letters = conn.prepare("SELECT about, body FROM sync_letters WHERE device_uuid=?1")?.query_map([reader], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for (about, body) in letters {
        if prints.contains(&print_of(&body)) { conn.execute("DELETE FROM sync_letters WHERE device_uuid=?1 AND about=?2", [reader, &about])?; }
    }
    let known = print_of(&serde_json::to_string(&Letter::Known(known_to(conn, reader)?))?);
    if prints.contains(&known) { conn.execute("UPDATE sync_told SET print=?2 WHERE device_uuid=?1", params![reader, known])?; }
    Ok(())
}

/// Reads letters from a paired device. Returns the receipt for them. Reading one twice changes
/// nothing. A letter that a newer version invented is left alone.
pub fn receive(conn: &Connection, own: &str, from: &str, bytes: &[u8], now: i64) -> Result<(Vec<u8>, News)> {
    let letters: Vec<(u32, serde_json::Value)> = serde_json::from_slice(bytes)?;
    ensure!(letters.len() <= MOST_LETTERS, "the other device sent too many letters at once");
    let (mut receipt, mut news) = (Vec::new(), News::default());
    for (print, letter) in letters {
        receipt.extend(print.to_le_bytes());
        let Ok(letter) = serde_json::from_value::<Letter>(letter) else { continue };
        if !letter.about().is_empty() && (!is_uuid(letter.about()) || letter.about() == own || letter.about() == from) { continue; }
        read(conn, own, from, letter, now, &mut news)?;
    }
    Ok((receipt, news))
}

fn read(conn: &Connection, own: &str, from: &str, letter: Letter, now: i64, news: &mut News) -> Result<()> {
    match letter {
        Letter::Known(known) => {
            conn.execute("DELETE FROM sync_suggested WHERE via=?1", [from])?;
            for (device, name) in known.iter().take(MOST_KNOWN).filter(|(device, _)| is_uuid(device) && device != own && device != from) {
                conn.execute("INSERT OR REPLACE INTO sync_suggested(via, device_uuid, name) VALUES (?1,?2,?3)", [from, device, &names::tidy(name)])?;
            }
            // It cannot pass on anything between this device and one it no longer knows.
            conn.execute("DELETE FROM sync_links WHERE via=?1 AND state IN ('asked','asks','answered') AND device_uuid NOT IN (SELECT device_uuid FROM sync_suggested WHERE via=?1)", [from])?;
        }
        Letter::Asks { who, name, id, left } => {
            if !is_uuid(&id) || left <= 0 { return Ok(()); }
            match find(conn, &who)? {
                Some(link) if link.id == id => return Ok(()),
                // Both asked at once. The device in the middle sees that and links them.
                Some(link) if link.state == "asked" && link.via == from => return Ok(()),
                // Both asked at once through different devices. One of the two requests is enough.
                Some(link) if link.state == "asked" => {
                    if own > who.as_str() { return Ok(()); }
                    write(conn, &link.via, &Letter::Cancel { who: who.clone(), id: link.id })?;
                    save(conn, &Link { who: who.clone(), via: from.into(), name: names::tidy(&name), id: id.clone(), state: "answered".into(), until: now + left.min(LIFE_MS) })?;
                    return write(conn, from, &Letter::Answer { who, id, yes: true });
                }
                _ => {}
            }
            let name = names::tidy(&name);
            news.asked = Some((name.clone(), name_of(conn, from)?.unwrap_or_default()));
            save(conn, &Link { who, via: from.into(), name, id, state: "asks".into(), until: now + left.min(LIFE_MS) })?;
        }
        Letter::Linked { who, name, id, pair, key, at } => {
            let Some(link) = find(conn, &who)?.filter(|link| link.via == from && link.id == id && matches!(link.state.as_str(), "asked" | "answered") && is_open(link.until, now)) else { return Ok(()) };
            // Used up, whatever comes of it.
            conn.execute("DELETE FROM sync_links WHERE device_uuid=?1", [&who])?;
            if !is_uuid(&pair) || !is_fingerprint(&key) { return Ok(()); }
            if let Some(peer) = sync_store::get_peer(conn, &who)? {
                // Nobody can change the key of a device that is paired already. The same key means
                // that only the other one had removed the pair.
                if peer.cert_fp != key { log::warn!("sync: {from} named another key for {who}, which is paired already"); return Ok(()); }
                sync_store::set_pairing_id(conn, &who, Some(&pair))?;
                news.linked.push((who, Vec::new()));
                return Ok(());
            }
            let via_name = name_of(conn, from)?.unwrap_or_default();
            let name = Some(names::tidy(&name)).filter(|name| !name.is_empty()).unwrap_or(link.name);
            sync_store::upsert_peer(conn, &who, &name, &key)?;
            sync_store::set_pairing_id(conn, &who, Some(&pair))?;
            let settings: Vec<String> = engine::SYNCABLE_SETTINGS.iter().map(|key| key.to_string()).collect();
            sync_store::seed_setting_stamps(conn, own, &settings)?;
            conn.execute("INSERT OR REPLACE INTO sync_introduced(device_uuid, via, via_name, until_ms) VALUES (?1,?2,?3,?4)", params![who, from, via_name, link.until])?;
            conn.execute("DELETE FROM sync_unwanted WHERE device_uuid=?1", [&who])?;
            news.linked.push((who, at.into_iter().filter(is_useful).take(MOST_PLACES).collect()));
        }
        Letter::Over { who, id, why } => {
            let Some(link) = find(conn, &who)?.filter(|link| link.via == from && link.id == id) else { return Ok(()) };
            let state = match why { End::Declined => "declined", End::Full => "full", End::Withdrawn | End::Gone => "gone" };
            if link.state == "asked" { save(conn, &Link { state: state.into(), until: now + LIFE_MS, ..link })?; }
            else { conn.execute("DELETE FROM sync_links WHERE device_uuid=?1", [&who])?; }
        }
        Letter::Ask { who, id, left } => {
            if !is_uuid(&id) || left <= 0 { return Ok(()); }
            let over = |why| write(conn, from, &Letter::Over { who: who.clone(), id: id.clone(), why });
            if !is_reachable(conn, from)? || !is_reachable(conn, &who)? { return over(End::Gone); }
            let known: Option<String> = conn.query_row("SELECT id FROM sync_requests WHERE asker=?1 AND target=?2", [from, &who], |r| r.get(0)).optional()?;
            if known.as_ref() == Some(&id) || is_over(conn, &id)? { return Ok(()); }
            if let Some((other, _)) = request(conn, &who, from, now)? { return introduce(conn, (&who, &other), (from, &id), now); }
            end(conn, from, &who)?;
            let (all, own): (i64, i64) = conn.query_row("SELECT COUNT(*), COALESCE(SUM(asker=?1),0) FROM sync_requests", [from], |r| Ok((r.get(0)?, r.get(1)?)))?;
            if all >= MOST_REQUESTS || own >= MOST_FROM_ONE { return over(End::Full); }
            let until = now + left.min(LIFE_MS);
            conn.execute("INSERT INTO sync_requests(asker, target, id, until_ms) VALUES (?1,?2,?3,?4)", params![from, who, id, until])?;
            write(conn, &who, &Letter::Asks { who: from.into(), name: name_of(conn, from)?.unwrap_or_default(), id, left: until })?;
        }
        Letter::Answer { who, id, yes } => {
            match request(conn, &who, from, now)? {
                // It has read the question, also if the receipt never came.
                Some((known, _)) if known == id => { conn.execute("DELETE FROM sync_letters WHERE device_uuid=?1 AND about=?2", [from, &who])?; }
                // An answer to an earlier request. The letter about the new one must still arrive.
                Some((known, until)) => return write(conn, from, &Letter::Asks { name: name_of(conn, &who)?.unwrap_or_default(), who, id: known, left: until }),
                None => return write(conn, from, &Letter::Over { who, id, why: End::Gone }),
            }
            if yes { return introduce(conn, (&who, &id), (from, &id), now); }
            end(conn, &who, from)?;
            write(conn, &who, &Letter::Over { who: from.into(), id, why: End::Declined })?;
        }
        Letter::Cancel { who, id } => {
            if request(conn, from, &who, now)?.is_some_and(|(known, _)| known == id) {
                end(conn, from, &who)?;
                write(conn, &who, &Letter::Over { who: from.into(), id, why: End::Withdrawn })?;
            }
        }
    }
    Ok(())
}

/// A request that waits here: its ID, and until when.
fn request(conn: &Connection, asker: &str, target: &str, now: i64) -> Result<Option<(String, i64)>> {
    let found: Option<(String, i64)> = conn.query_row("SELECT id, until_ms FROM sync_requests WHERE asker=?1 AND target=?2", [asker, target], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    Ok(found.filter(|(_, until)| is_open(*until, now)))
}

/// Takes a request off the list. Its ID is kept: a device that went away before the receipt
/// arrived sends the same letter again when it is back, and that is not a new request.
fn end(conn: &Connection, asker: &str, target: &str) -> Result<()> {
    conn.execute("INSERT OR REPLACE INTO sync_requests_over(id, until_ms) SELECT id, until_ms FROM sync_requests WHERE asker=?1 AND target=?2", [asker, target])?;
    conn.execute("DELETE FROM sync_requests WHERE asker=?1 AND target=?2", [asker, target])?;
    conn.execute("DELETE FROM sync_requests_over WHERE id NOT IN (SELECT id FROM sync_requests_over ORDER BY until_ms DESC LIMIT ?1)", [MOST_OVER])?;
    Ok(())
}

fn is_over(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn.query_row("SELECT EXISTS(SELECT 1 FROM sync_requests_over WHERE id=?1)", [id], |r| r.get(0))?)
}

/// Both said yes. Gives each device what it needs to recognize the other, and forgets the request.
fn introduce(conn: &Connection, a: (&str, &str), b: (&str, &str), now: i64) -> Result<()> {
    end(conn, a.0, b.0)?;
    end(conn, b.0, a.0)?;
    // If both asked, the second request was never on the list.
    for id in [a.1, b.1] { conn.execute("INSERT OR IGNORE INTO sync_requests_over(id, until_ms) VALUES (?1,?2)", params![id, now + LIFE_MS])?; }
    let pair = new_id();
    for ((reader, id), (who, _)) in [(a, b), (b, a)] {
        let Some(peer) = sync_store::get_peer(conn, who)? else { return Ok(()) };
        write(conn, reader, &Letter::Linked { who: who.into(), name: names::tidy(&peer.name), id: id.into(), pair: pair.clone(), key: peer.cert_fp, at: Vec::new() })?;
    }
    Ok(())
}

/// How things stand with a device that this one is not paired with.
#[derive(Debug, Clone, PartialEq)]
struct Link { who: String, via: String, name: String, id: String, state: String, until: i64 }

fn find(conn: &Connection, who: &str) -> Result<Option<Link>> {
    Ok(conn.query_row("SELECT device_uuid, via, name, id, state, until_ms FROM sync_links WHERE device_uuid=?1", [who],
        |r| Ok(Link { who: r.get(0)?, via: r.get(1)?, name: r.get(2)?, id: r.get(3)?, state: r.get(4)?, until: r.get(5)? })).optional()?)
}

fn save(conn: &Connection, link: &Link) -> Result<()> {
    conn.execute("INSERT OR REPLACE INTO sync_links(device_uuid, via, name, id, state, until_ms) VALUES (?1,?2,?3,?4,?5,?6)", params![link.who, link.via, link.name, link.id, link.state, link.until])?;
    Ok(())
}

/// Somebody tapped Link for a device: a yes if it has asked, and else a request to it.
/// `prefer` says whether a device in the middle can be reached now. Returns the one that is used.
pub fn agree(conn: &Connection, who: &str, now: i64, prefer: impl Fn(&str) -> bool) -> Result<String> {
    let waiting = find(conn, who)?.filter(|link| is_open(link.until, now));
    if let Some(link) = waiting {
        match link.state.as_str() {
            "asks" => {
                write(conn, &link.via, &Letter::Answer { who: who.into(), id: link.id.clone(), yes: true })?;
                save(conn, &Link { state: "answered".into(), ..link.clone() })?;
                return Ok(link.via);
            }
            "asked" | "answered" => return Ok(link.via),
            _ => {}
        }
    }
    ensure!(sync_store::get_peer(conn, who)?.is_none(), "These two devices are paired already");
    let mut known = conn.prepare("SELECT via, name FROM sync_suggested WHERE device_uuid=?1 ORDER BY via")?.query_map([who], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    known.sort_by_key(|(via, _)| !prefer(via));
    let (via, name) = known.into_iter().next().ok_or_else(|| anyhow!("None of your paired devices knows this one any more"))?;
    let link = Link { who: who.into(), via: via.clone(), name, id: new_id(), state: "asked".into(), until: now + LIFE_MS };
    write(conn, &via, &Letter::Ask { who: who.into(), id: link.id.clone(), left: link.until })?;
    save(conn, &link)?;
    Ok(via)
}

/// Somebody said no to a device, or no longer wants to ask it. It is not suggested again.
pub fn decline(conn: &Connection, who: &str) -> Result<()> {
    if let Some(link) = find(conn, who)? {
        match link.state.as_str() {
            "asks" | "answered" => write(conn, &link.via, &Letter::Answer { who: who.into(), id: link.id, yes: false })?,
            "asked" => write(conn, &link.via, &Letter::Cancel { who: who.into(), id: link.id })?,
            _ => {}
        }
        conn.execute("DELETE FROM sync_links WHERE device_uuid=?1", [who])?;
    }
    stop_suggesting(conn, who)
}

pub fn stop_suggesting(conn: &Connection, who: &str) -> Result<()> {
    conn.execute("INSERT OR IGNORE INTO sync_unwanted(device_uuid) VALUES (?1)", [who])?;
    Ok(())
}

/// The first direct connection. The other device has shown that it holds the key that this one
/// was told about, and the two are a pair like any other. Returns whether this was news.
pub fn met(conn: &Connection, peer: &str) -> Result<bool> { Ok(conn.execute("DELETE FROM sync_introduced WHERE device_uuid=?1", [peer])? > 0) }

/// Who introduced a device that this one has not met yet.
pub fn introduced_by(conn: &Connection, peer: &str) -> Option<String> {
    conn.query_row("SELECT via_name FROM sync_introduced WHERE device_uuid=?1", [peer], |r| r.get(0)).optional().ok().flatten()
}

/// Ends what is over its time. Returns the devices that were linked and never met, which are no
/// longer paired, and whether anything changed.
pub fn expire(conn: &Connection, now: i64) -> Result<(Vec<String>, bool)> {
    let longest = now + LIFE_MS + 86_400_000;
    let mut changed = 0;
    let old = "until_ms NOT BETWEEN ?1 AND ?2";
    changed += conn.execute(&format!("DELETE FROM sync_requests WHERE {old}"), [now, longest])?;
    conn.execute(&format!("DELETE FROM sync_requests_over WHERE {old}"), [now, longest])?;
    changed += conn.execute(&format!("DELETE FROM sync_links WHERE {old} AND state<>'asked'"), [now, longest])?;
    changed += conn.execute(&format!("UPDATE sync_links SET state='expired', until_ms=?1+{LIFE_MS} WHERE {old}"), [now, longest])?;
    let never_met = conn.prepare(&format!("SELECT device_uuid, via, name FROM sync_introduced JOIN sync_peers USING(device_uuid) WHERE {old}"))?
        .query_map([now, longest], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;
    for (who, via, name) in &never_met {
        sync_store::remove_peer(conn, who)?;
        if sync_store::get_peer(conn, via)?.is_some() { save(conn, &Link { who: who.clone(), via: via.clone(), name: name.clone(), id: new_id(), state: "unmet".into(), until: now + LIFE_MS })?; }
    }
    Ok((never_met.iter().map(|(who, ..)| who.clone()).collect(), changed > 0 || !never_met.is_empty()))
}

/// A device that this one could link with, or is about to, for the Sync page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Introduction {
    pub uuid: String,
    pub name: String,
    /// The paired device that knows both.
    pub via: String,
    /// `known`: could be linked. `asked`: waits for the other person. `asks`: waits for an answer
    /// here. `answered`: waits for the device in the middle. `declined`, `expired`, `gone`,
    /// `full` and `unmet`: ended, and why.
    pub state: String,
    /// Somebody said no here or removed the pair, so it is only offered where one looks for it.
    pub quiet: bool,
}

pub fn list(conn: &Connection, own: &str, now: i64, prefer: impl Fn(&str) -> bool) -> Result<Vec<Introduction>> {
    let links = conn.prepare("SELECT device_uuid, name, via, state FROM sync_links WHERE until_ms>=?1")?
        .query_map([now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<Vec<(String, String, String, String)>>>()?;
    let mut known = conn.prepare("SELECT device_uuid, name, via, 'known' FROM sync_suggested ORDER BY via")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<Vec<(String, String, String, String)>>>()?;
    known.sort_by_key(|(_, _, via, _)| !prefer(via));
    let mut found: Vec<Introduction> = Vec::new();
    for (uuid, name, via, state) in links.into_iter().chain(known) {
        if uuid == own || found.iter().any(|found| found.uuid == uuid) || state != "asks" && sync_store::get_peer(conn, &uuid)?.is_some() { continue; }
        let quiet = state == "known" && conn.query_row("SELECT EXISTS(SELECT 1 FROM sync_unwanted WHERE device_uuid=?1)", [&uuid], |r| r.get(0))?;
        let name = if name.is_empty() { "Unnamed device".to_string() } else { name };
        found.push(Introduction { uuid, name, via: name_of(conn, &via)?.unwrap_or_default(), state, quiet });
    }
    found.sort_by_key(|found| (found.state != "asks", found.name.to_lowercase()));
    Ok(found)
}
