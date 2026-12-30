//! Reads a word that was a fixed one in the source of the copy of Verenu that wrote it.
//! There are few of them, and each is kept once and for good.
use serde::{Deserialize, Deserializer};
use std::collections::HashSet;
use std::sync::Mutex;

/// By another name, because Serde takes `&'static str` for something borrowed from its input.
pub(crate) type Word = &'static str;

fn fixed(word: String) -> &'static str {
    static WORDS: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut words = WORDS.lock().unwrap_or_else(|error| error.into_inner());
    let words = words.get_or_insert_default();
    if let Some(known) = words.get(word.as_str()) {
        return known;
    }
    let word: &'static str = Box::leak(word.into_boxed_str());
    words.insert(word);
    word
}

pub(crate) fn one<'de, D: Deserializer<'de>>(from: D) -> Result<&'static str, D::Error> {
    String::deserialize(from).map(fixed)
}

pub(crate) fn maybe<'de, D: Deserializer<'de>>(from: D) -> Result<Option<&'static str>, D::Error> {
    Ok(Option::<String>::deserialize(from)?.map(fixed))
}

pub(crate) fn many<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<&'static str>, D::Error> {
    Ok(Vec::<String>::deserialize(from)?.into_iter().map(fixed).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_word_is_kept_once() {
        let (first, second) = (super::fixed("delivered".into()), super::fixed("delivered".into()));
        assert!(std::ptr::eq(first, second));
    }
}
