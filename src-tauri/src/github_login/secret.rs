//! What GitHub gives to somebody who signs in, in a form that is hard to leak by accident.

use zeroize::Zeroizing;

/// A token or a device code. It prints as `[hidden]`, cannot be serialized, and its memory is
/// wiped when it goes away.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Secret(Zeroizing<String>);

impl Secret {
    /// Longer than anything GitHub documents.
    const LONGEST: usize = 1024;

    pub(super) fn new(text: String) -> Self { Self(Zeroizing::new(text)) }

    /// The real text. Only for the requests in `wire` and the secret stores in `vault`.
    pub(super) fn expose(&self) -> &str { &self.0 }

    /// Whether this can be a token at all, and fits on one line of the saved form.
    pub(super) fn is_plausible(&self) -> bool {
        (1..=Self::LONGEST).contains(&self.0.len()) && self.0.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte))
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("[hidden]") }
}

impl std::fmt::Display for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("[hidden]") }
}

impl<'de> serde::Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> { String::deserialize(deserializer).map(Self::new) }
}

/// One account's login, as it lies in the secret store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Login {
    /// GitHub's number for the account. It stays the same when the account is renamed.
    pub account: u64,
    pub access: Secret,
    /// Seconds since 1970.
    pub access_until: i64,
    pub refresh: Secret,
}

impl Login {
    const VERSION: &str = "1";

    pub(super) fn to_record(&self) -> Secret {
        use std::fmt::Write;
        // Room for everything, so the text never moves and leaves a copy behind.
        let mut text = String::with_capacity(64 + self.access.expose().len() + self.refresh.expose().len());
        let _ = write!(text, "{}\n{}\n{}\n{}\n{}", Self::VERSION, self.account, self.access_until, self.access.expose(), self.refresh.expose());
        Secret::new(text)
    }

    pub(super) fn from_record(record: &Secret) -> Option<Self> {
        let mut lines = record.expose().split('\n');
        if lines.next()? != Self::VERSION { return None; }
        let login = Self {
            account: lines.next()?.parse().ok()?,
            access_until: lines.next()?.parse().ok()?,
            access: Secret::new(lines.next()?.to_owned()),
            refresh: Secret::new(lines.next()?.to_owned()),
        };
        (lines.next().is_none() && login.access.is_plausible() && login.refresh.is_plausible()).then_some(login)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two of these fit a type that can be serialized, and then the line below does not compile.
    trait NotSerialized<Which> { fn is_true() {} }
    impl<T: ?Sized> NotSerialized<()> for T {}
    impl<T: ?Sized + serde::Serialize> NotSerialized<u8> for T {}

    #[test]
    fn a_secret_neither_prints_nor_serializes() {
        let login = Login { account: 7, access: Secret::new("gho_canary".into()), access_until: 1, refresh: Secret::new("ghr_canary".into()) };
        for text in [format!("{login:?}"), format!("{login:#?}"), format!("{} {:?}", login.access, login.refresh)] {
            assert!(!text.contains("canary") && text.contains("[hidden]"), "{text}");
        }
        <Secret as NotSerialized<_>>::is_true();
        <Login as NotSerialized<_>>::is_true();
    }

    #[test]
    fn the_saved_form_reads_back_and_refuses_anything_else() {
        let login = Login { account: 583231, access: Secret::new("gho_a".into()), access_until: 1_800_000_000, refresh: Secret::new("ghr_b".into()) };
        let record = login.to_record();
        assert_eq!(Login::from_record(&record).unwrap(), login);
        let text = record.expose();
        for broken in ["", "1", "2\n1\n1\na\nb", "1\nx\n1\na\nb", "1\n1\n1\n\nb", "1\n1\n1\na b\nc", &format!("{text}\nmore"), &text[..text.len() - 6]] {
            assert!(Login::from_record(&Secret::new(broken.to_owned())).is_none(), "{broken:?}");
        }
    }
}
