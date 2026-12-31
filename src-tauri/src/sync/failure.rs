//! Why a sync did not happen. The reason is set where the failure happens and travels with
//! the error, so pages and analytics never have to read its text.

use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use super::compat::Outdated;

/// The codes are shown to people as text by `deviceState.ts` and listed in `docs/ANALYTICS.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// There is no way to the other device right now.
    Offline,
    /// The other device is on, but nothing answers for Verenu.
    NotOpen,
    /// Silence. It may be asleep, away, or behind a firewall, and nothing here can tell which.
    NoAnswer,
    /// This device's own firewall stopped the connection.
    Blocked,
    /// macOS does not let Verenu use the local network.
    LocalNetwork,
    /// The connection ended early.
    Interrupted,
    /// The other device does not know this one, or knows it by an earlier key.
    NotRecognized,
    /// The other device answers with another key than the one it was paired with.
    KeyChanged,
    /// This device's key exists but cannot be read.
    KeyUnreadable,
    /// This device's key is gone, and other devices are paired with it.
    KeyMissing,
    UpdateHere,
    UpdateThere,
    /// So far apart that it is not known which one is behind.
    UpdateBoth,
    StorageFull,
    Other,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::NotOpen => "not_open",
            Self::NoAnswer => "no_answer",
            Self::Blocked => "blocked",
            Self::LocalNetwork => "local_network",
            Self::Interrupted => "interrupted",
            Self::NotRecognized => "not_recognized",
            Self::KeyChanged => "key_changed",
            Self::KeyUnreadable => "key_unreadable",
            Self::KeyMissing => "key_missing",
            Self::UpdateHere => "update_here",
            Self::UpdateThere => "update_there",
            Self::UpdateBoth => "update_both",
            Self::StorageFull => "storage_full",
            Self::Other => "other",
        }
    }

    /// A device that is off, asleep, or away is normal. It catches up when it is back.
    pub fn is_failure(self) -> bool { !matches!(self, Self::Offline | Self::NotOpen | Self::NoAnswer) }

    /// Whether another address may still work.
    pub fn is_about_the_route(self) -> bool {
        matches!(self, Self::Offline | Self::NotOpen | Self::NoAnswer | Self::Blocked | Self::LocalNetwork | Self::Interrupted)
    }

    /// When every address failed in its own way, the one that says most about it wins.
    pub fn weight(self) -> u8 {
        match self {
            Self::Offline => 0,
            Self::NoAnswer => 1,
            Self::NotOpen => 2,
            Self::Interrupted => 3,
            Self::Blocked => 4,
            Self::LocalNetwork => 5,
            _ => 6,
        }
    }

    pub fn of(error: &anyhow::Error) -> Self {
        error.chain().find_map(|cause| {
            if let Some(failure) = cause.downcast_ref::<Failure>() { return Some(failure.reason); }
            if let Some(outdated) = cause.downcast_ref::<Outdated>() {
                return Some(match outdated { Outdated::Here => Self::UpdateHere, Outdated::There => Self::UpdateThere });
            }
            if let Some(rusqlite::Error::SqliteFailure(error, _)) = cause.downcast_ref::<rusqlite::Error>() {
                return (error.code == rusqlite::ErrorCode::DiskFull).then_some(Self::StorageFull);
            }
            match cause.downcast_ref::<std::io::Error>()?.kind() {
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Some(Self::StorageFull),
                ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
                | ErrorKind::BrokenPipe | ErrorKind::NotConnected => Some(Self::Interrupted),
                ErrorKind::TimedOut => Some(Self::NoAnswer),
                _ => None,
            }
        }).unwrap_or(Self::Other)
    }

    /// What an attempt to connect ran into. `lan_is_off` is only asked where it matters.
    pub fn of_connect(error: &std::io::Error, address: SocketAddr, lan_is_off: impl FnOnce() -> bool) -> Self {
        match error.kind() {
            ErrorKind::ConnectionRefused => Self::NotOpen,
            ErrorKind::TimedOut => Self::NoAnswer,
            ErrorKind::PermissionDenied => Self::Blocked,
            ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted => Self::Interrupted,
            // macOS answers this at once while Verenu may not use the local network, and also
            // for a device that is gone, so the answer has to be checked.
            ErrorKind::HostUnreachable if matches!(address.ip(), IpAddr::V4(ip) if ip.is_private()) && lan_is_off() => Self::LocalNetwork,
            _ => Self::Offline,
        }
    }

    /// The fixed answers that builds before the reasons send over the JSON messages.
    pub fn of_answer(message: &str) -> Self {
        let has = |text: &str| message.contains(text);
        if has("not paired with this device") || has("certificate does not match") { Self::NotRecognized }
        else if has("Verenu on this device is too old") { Self::UpdateHere }
        else if has("Verenu on the other device is too old") { Self::UpdateThere }
        else if has("much older Verenu") || has("must run the same Verenu version") { Self::UpdateBoth }
        else { Self::Other }
    }
}

/// Whether macOS keeps Verenu off the local network. A multicast packet needs no other device,
/// so "no route" can only mean the permission. The packet is a single byte nobody listens to.
pub fn local_network_is_off() -> bool {
    cfg!(target_os = "macos") && std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| socket.send_to(&[0], (Ipv4Addr::new(224, 0, 0, 251), 9)))
        .is_err_and(|error| error.kind() == ErrorKind::HostUnreachable)
}

#[derive(Debug)]
pub struct Failure { pub reason: Reason, text: String }

impl Failure {
    pub fn new(reason: Reason, text: impl Into<String>) -> Self { Self { reason, text: text.into() } }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { formatter.write_str(&self.text) }
}

impl std::error::Error for Failure {}

/// An error message that the other device sent.
pub fn peer_error(message: &str) -> anyhow::Error {
    Failure::new(Reason::of_answer(message), format!("peer error: {message}")).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{anyhow, Context};

    #[test]
    fn reasons_survive_context_and_come_from_types() {
        let failure = anyhow::Error::from(Failure::new(Reason::KeyChanged, "x")).context("while syncing");
        assert_eq!(Reason::of(&failure), Reason::KeyChanged);
        assert_eq!(Reason::of(&Outdated::Here.into()), Reason::UpdateHere);
        let full = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL), None);
        assert_eq!(Reason::of(&Err::<(), _>(full).context("sync: snippets upsert failed").unwrap_err()), Reason::StorageFull);
        assert_eq!(Reason::of(&std::io::Error::from(ErrorKind::ConnectionReset).into()), Reason::Interrupted);
        // Words alone never decide.
        assert_eq!(Reason::of(&anyhow!("not paired, identity changed, storage full")), Reason::Other);
    }

    #[test]
    fn a_device_that_is_away_is_not_a_failure() {
        for reason in [Reason::Offline, Reason::NotOpen, Reason::NoAnswer] { assert!(!reason.is_failure()); }
        for reason in [Reason::Blocked, Reason::LocalNetwork, Reason::KeyChanged, Reason::NotRecognized, Reason::Other] { assert!(reason.is_failure()); }
    }

    #[test]
    fn connecting_says_what_is_known_and_no_more() {
        let lan: SocketAddr = "192.168.0.9:50000".parse().unwrap();
        let tailscale: SocketAddr = "100.100.0.9:50000".parse().unwrap();
        let of = |kind: ErrorKind, address, off: bool| Reason::of_connect(&kind.into(), address, || off);
        assert_eq!(of(ErrorKind::ConnectionRefused, lan, true), Reason::NotOpen);
        assert_eq!(of(ErrorKind::TimedOut, lan, true), Reason::NoAnswer);
        assert_eq!(of(ErrorKind::PermissionDenied, lan, false), Reason::Blocked);
        assert_eq!(of(ErrorKind::HostUnreachable, lan, true), Reason::LocalNetwork);
        assert_eq!(of(ErrorKind::HostUnreachable, lan, false), Reason::Offline);
        assert_eq!(of(ErrorKind::HostUnreachable, tailscale, true), Reason::Offline);
        assert_eq!(of(ErrorKind::NetworkUnreachable, lan, true), Reason::Offline);
    }

    #[test]
    fn answers_of_older_builds_get_a_reason() {
        for (text, reason) in [
            ("not paired with this device", Reason::NotRecognized),
            ("certificate does not match the paired device", Reason::NotRecognized),
            (&*Outdated::Here.to_string(), Reason::UpdateHere),
            (&*Outdated::There.to_string(), Reason::UpdateThere),
            ("One of these devices has a much older Verenu. Update Verenu on both and try again.", Reason::UpdateBoth),
            ("anything else", Reason::Other),
        ] { assert_eq!(Reason::of(&peer_error(text)), reason, "{text}"); }
    }
}
