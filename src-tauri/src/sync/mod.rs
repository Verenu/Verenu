pub(crate) mod compat;
pub(crate) mod engine;
pub(crate) mod identity;
pub(crate) mod manager;
pub(crate) mod pairing;
pub(crate) mod protocol;
pub(crate) mod secrets;
pub(crate) mod store;
pub(crate) mod transport;

pub use manager::SyncManager;

#[cfg(all(test, target_os = "linux"))]
mod bench;

#[cfg(test)]
mod tests;
