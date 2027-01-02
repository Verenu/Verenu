pub(crate) mod archive;
pub(crate) mod benchmark;
pub mod credentials;
pub mod db;
#[cfg_attr(not(desktop), allow(dead_code))]
pub mod db_upgrade;
pub mod dictionary;
#[cfg(target_os = "macos")]
pub(crate) mod keychain;
pub mod snippets;
pub mod store;
