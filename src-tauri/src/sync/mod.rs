pub(crate) mod badges;
pub(crate) mod catch_up;
pub(crate) mod compat;
pub(crate) mod compare;
pub(crate) mod engine;
pub(crate) mod failure;
pub(crate) mod identity;
pub(crate) mod introductions;
pub(crate) mod ledger;
pub(crate) mod limits;
pub(crate) mod line;
pub(crate) mod link;
pub(crate) mod local_apps;
pub(crate) mod manager;
pub(crate) mod mute_holders;
pub(crate) mod names;
pub(crate) mod office;
pub(crate) mod pairing;
pub(crate) mod path;
pub(crate) mod protocol;
pub(crate) mod secrets;
pub(crate) mod store;
pub(crate) mod transport;
pub(crate) mod wire;

pub use manager::SyncManager;

#[cfg(all(test, target_os = "linux"))]
mod bench;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod badge_tests;
#[cfg(test)]
mod introduction_tests;
#[cfg(test)]
mod link_tests;
#[cfg(test)]
mod line_tests;
#[cfg(test)]
mod news_tests;
#[cfg(test)]
mod office_tests;
#[cfg(test)]
mod wire_tests;
#[cfg(test)]
mod word_count_tests;
