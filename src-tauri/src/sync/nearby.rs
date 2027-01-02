use mdns_sd::{IfKind, IfPredicate, ServiceDaemon, ServiceEvent, ServiceInfo};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;

use super::*;
use crate::sync::office::EVERYONE;

const SERVICE_TYPE: &str = "_verenu._tcp.local.";
const LEASE: Duration = Duration::from_secs(30);

pub(crate) const PAGE_CLOSED: &str = "The other device is not open for pairing. Open Settings > Sync on it, then try again.";

#[derive(Default)]
pub(crate) struct Page { until: Option<Instant>, watched: bool }

impl Page {
    pub fn renew(&mut self, now: Instant) -> bool {
        self.until = Some(now + LEASE);
        !std::mem::replace(&mut self.watched, true)
    }

    pub fn close(&mut self) { self.until = None; }

    pub fn is_open(&self, now: Instant) -> bool { self.until.is_some_and(|until| now < until) }

    pub fn next(&mut self, now: Instant) -> Option<Instant> {
        if !self.is_open(now) { self.until = None; self.watched = false; }
        self.until
    }
}

pub(crate) struct Nearby { daemon: ServiceDaemon, shown: Option<String> }

impl Nearby {
    pub fn into_daemon(self) -> ServiceDaemon { self.daemon }

    fn hide(&mut self) {
        if let Some(name) = self.shown.take() { let _ = self.daemon.unregister(&name); log::info!("sync: no longer visible for pairing"); }
    }
}

impl SyncManager {
    pub async fn note_page(&self, open: bool) {
        let watch = {
            let mut page = self.inner.page.lock().expect("page lock");
            if open { page.renew(Instant::now()) } else { page.close(); false }
        };
        self.update_nearby(false).await;
        if !watch { return; }
        let manager = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let next = manager.inner.page.lock().expect("page lock").next(Instant::now());
                let Some(next) = next else { break };
                tokio::time::sleep_until(next.into()).await;
            }
            manager.update_nearby(false).await;
        });
    }

    pub(super) async fn update_nearby(&self, renamed: bool) {
        if let Err(error) = self.reconcile_nearby(renamed).await { log::warn!("sync: devices nearby cannot be found: {error:#}"); }
    }

    pub(super) fn show_new_name(&self) {
        let manager = self.clone();
        tauri::async_runtime::spawn(async move { manager.update_nearby(true).await; });
    }

    pub(super) async fn reconcile_nearby(&self, renamed: bool) -> Result<()> {
        crate::legal_consent::require_network()?;
        if !self.inner.available.load(Ordering::Acquire) { return Ok(()); }
        let mut nearby = self.inner.mdns.lock().await;
        let open = self.inner.page.lock().expect("page lock").is_open(Instant::now());
        if !open && conn_peers(&self.inner.db).is_empty() {
            if let Some(mut nearby) = nearby.take() { nearby.hide(); let _ = nearby.daemon.shutdown(); }
            self.inner.discovered.lock().expect("discovered lock").clear();
            return Ok(());
        }
        let nearby = match &mut *nearby {
            Some(nearby) => nearby,
            none => none.insert(Nearby { daemon: self.look_for_devices()?, shown: None }),
        };
        if !open { nearby.hide(); }
        else if nearby.shown.is_none() || renamed {
            let service = self.own_service()?;
            let name = service.get_fullname().to_string();
            nearby.daemon.register(service).map_err(|e| anyhow!("mDNS registration failed: {e}"))?;
            nearby.shown = Some(name);
        }
        Ok(())
    }

    fn own_service(&self) -> Result<ServiceInfo> {
        let (uuid, name, port) = {
            let guard = self.inner.identity.read().expect("identity lock");
            let identity = guard.as_ref().ok_or_else(|| anyhow!("identity missing"))?;
            (identity.uuid.clone(), identity.name.clone(), self.inner.listener_port.load(Ordering::Relaxed))
        };
        let instance = format!("verenu-{uuid}");
        let host = format!("verenu-{uuid}.local.");
        let mut props: HashMap<String, String> = [
            ("uuid", uuid.clone()),
            ("name", name),
            ("ver", PROTOCOL_VERSION.to_string()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        if let Some(address) = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|interface| match interface.ip() {
                IpAddr::V4(ip) if is_tailscale_address(ip) => Some(ip),
                _ => None,
            })
            .min()
        {
            props.insert("tailscale".into(), address.to_string());
        }
        // mdns-sd's automatic address selection can classify active macOS
        // interfaces as Unknown and publish only 127.0.0.1. Enumerate usable
        // IPv4 interfaces ourselves so peers receive a reachable LAN address.
        let mut lan_addresses: Vec<std::net::IpAddr> = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|interface| {
                let address = interface.ip();
                (is_discovery_interface_allowed(&interface.name, address, interface.is_p2p())
                    && is_discovery_advertised_address_allowed(address))
                .then_some(address)
            })
            .collect();
        // Some directly launched macOS app binaries see only loopback through
        // getifaddrs. A UDP route lookup does not send traffic and reliably
        // reveals the primary interface address in that environment.
        if lan_addresses.is_empty() {
            if let Ok(route_probe) = std::net::UdpSocket::bind("0.0.0.0:0") {
                if route_probe.connect("192.0.2.1:9").is_ok() {
                    if let Ok(local) = route_probe.local_addr() {
                        let address = local.ip();
                        if is_discovery_advertised_address_allowed(address) {
                            lan_addresses.push(address);
                        }
                    }
                }
            }
        }
        lan_addresses.sort_unstable();
        lan_addresses.dedup();
        if lan_addresses.is_empty() {
            log::warn!(
                "sync: no usable LAN address found; waiting for an interface"
            );
        } else {
            log::info!("sync: visible for pairing on {} addresses", lan_addresses.len());
        }
        let mut service = ServiceInfo::new(
            SERVICE_TYPE,
            &instance,
            &host,
            lan_addresses.as_slice(),
            port,
            Some(props),
        )
        .map_err(|e| anyhow!("mDNS service info invalid: {e}"))?
        .enable_addr_auto();
        service.set_interfaces(vec![IfKind::Predicate(IfPredicate::new(|interface| {
            is_discovery_interface_allowed(&interface.name, interface.ip(), interface.is_p2p())
                && is_discovery_advertised_address_allowed(interface.ip())
        }))]);
        Ok(service)
    }

    fn look_for_devices(&self) -> Result<ServiceDaemon> {
        let daemon = ServiceDaemon::new().map_err(|e| anyhow!("mDNS daemon failed to start: {e}"))?;
        daemon
            .disable_interface(IfKind::Predicate(IfPredicate::new(|interface| {
                !is_discovery_interface_allowed(&interface.name, interface.ip(), interface.is_p2p())
            })))
            .map_err(|e| anyhow!("mDNS interface filtering failed: {e}"))?;
        let receiver = daemon.browse(SERVICE_TYPE).map_err(|e| anyhow!("mDNS browse failed: {e}"))?;
        let inner = self.inner.clone();
        tauri::async_runtime::spawn(async move {
            while let Ok(event) = receiver.recv_async().await {
                match event {
                    ServiceEvent::ServiceResolved(info) => {
                        handle_resolved(&inner, *info);
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        let instance = listed_uuid(&fullname);
                        let changed = inner
                            .discovered
                            .lock()
                            .map(|mut d| d.remove(instance).is_some())
                            .unwrap_or(false);
                        if changed {
                            inner.emit_devices_changed();
                        }
                    }
                    _ => {}
                }
            }
        });
        Ok(daemon)
    }
}

pub(super) struct Group { socket: UdpSocket, joined: Mutex<HashSet<Ipv4Addr>> }

impl Group {
    pub fn open() -> Result<Self> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        #[cfg(target_os = "macos")]
        socket.set_reuse_port(true)?;
        // Windows cannot listen on the address of a group.
        let own = if cfg!(windows) { SocketAddr::from((Ipv4Addr::UNSPECIFIED, EVERYONE.port())) } else { EVERYONE };
        socket.bind(&own.into())?;
        socket.set_nonblocking(true)?;
        Ok(Self { socket: UdpSocket::from_std(socket.into())?, joined: Mutex::default() })
    }

    pub fn follow(&self, interfaces: &[if_addrs::Interface]) {
        let now: HashSet<Ipv4Addr> = interfaces.iter().filter(|interface| is_discovery_interface_allowed(&interface.name, interface.ip(), interface.is_p2p()))
            .filter_map(|interface| match interface.ip() { IpAddr::V4(ip) => Some(ip), IpAddr::V6(_) => None }).collect();
        let mut joined = self.joined.lock().expect("joined lock");
        if *joined == now { return; }
        let IpAddr::V4(group) = EVERYONE.ip() else { return };
        for ip in joined.difference(&now) { let _ = self.socket.leave_multicast_v4(group, *ip); }
        // Fails for a second address on the same network, which is fine.
        for ip in now.difference(&joined) { let _ = self.socket.join_multicast_v4(group, *ip); }
        *joined = now;
    }

    pub async fn receive(&self, buffer: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
        let (length, mut from) = self.socket.recv_from(buffer).await?;
        from.set_port(0);
        Ok((length, from))
    }

    pub fn send(&self, packet: &[u8]) {
        let networks: Vec<Ipv4Addr> = self.joined.lock().expect("joined lock").iter().copied().collect();
        for ip in networks {
            let sent = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).and_then(|socket| {
                socket.set_nonblocking(true)?;
                socket.bind(&SocketAddr::from((ip, 0)).into())?;
                socket.set_multicast_if_v4(&ip)?;
                socket.set_multicast_ttl_v4(1)?;
                socket.set_multicast_loop_v4(false)?;
                socket.send_to(packet, &EVERYONE.into())
            });
            if let Err(error) = sent { log::debug!("sync: no packet to everyone: {error}"); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_stops_talking_is_closed() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut page = Page::default();
        assert!(!page.is_open(start));
        assert!(page.renew(start), "somebody has to watch");
        assert!(!page.renew(at(10)), "and one is enough");
        assert!(page.is_open(at(39)));
        assert_eq!(page.next(at(30)), Some(at(40)));
        assert!(!page.is_open(at(40)));
        assert_eq!(page.next(at(40)), None);
        assert!(page.renew(at(50)), "a new page is watched again");
        page.close();
        assert!(!page.is_open(at(50)));
        assert!(!page.renew(at(51)));
        assert!(page.next(at(60)).is_some());
    }
}
