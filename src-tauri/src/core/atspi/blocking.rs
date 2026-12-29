//! zbus 6 has no blocking API. AT-SPI reads are short, ordered walks on plain
//! threads, so this keeps them that way.
use std::future::Future;
use std::sync::OnceLock;
use std::time::Duration;

use tokio::runtime::Runtime;
use zbus::connection::Builder;

/// zbus reads a connection's socket on the runtime that built it. This one has
/// its own thread, so replies arrive even while every pipeline worker waits.
fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("verenu-atspi")
            .enable_all()
            .build()
            .expect("the accessibility runtime needs one thread")
    })
}

#[cfg(test)]
pub(super) fn spawn(work: impl Future<Output = ()> + Send + 'static) {
    runtime().spawn(work);
}

/// Panics on a Tokio thread; see `with_connection`.
fn block_on<T>(future: impl Future<Output = T>) -> T {
    runtime().block_on(future)
}

#[derive(Clone)]
pub(super) struct Connection(zbus::Connection);

impl Connection {
    pub(super) fn session(timeout: Option<Duration>) -> zbus::Result<Self> {
        Self::build(Builder::session(), timeout)
    }

    pub(super) fn address(address: &str, timeout: Duration) -> zbus::Result<Self> {
        Self::build(Builder::address(address), Some(timeout))
    }

    fn build(builder: Builder<'_>, timeout: Option<Duration>) -> zbus::Result<Self> {
        let builder = match timeout {
            Some(timeout) => builder.method_timeout(timeout),
            None => builder,
        };
        block_on(builder.build()).map(Self)
    }

    /// A connection and the other end of it, without a bus.
    #[cfg(test)]
    pub(super) fn pair(timeout: Duration) -> zbus::Result<(Self, zbus::Connection)> {
        block_on(async {
            let (ours, theirs) = std::os::unix::net::UnixStream::pair()?;
            let guid = zbus::Guid::generate();
            let client = Builder::unix_stream(ours).p2p().method_timeout(timeout).build();
            let server = Builder::unix_stream(theirs).server(guid).p2p().build();
            let (client, server) = tokio::try_join!(client, server)?;
            Ok((Self(client), server))
        })
    }

    pub(super) fn is_closed(&self) -> bool {
        self.0.is_closed()
    }

    pub(super) fn call_method<B>(
        &self,
        destination: Option<&str>,
        path: &str,
        interface: Option<&str>,
        method: &str,
        body: &B,
    ) -> zbus::Result<zbus::Message>
    where
        B: serde::ser::Serialize + zbus::DynamicType,
    {
        block_on(self.0.call_method(destination, path, interface, method, body))
    }
}
