//! What the operating system knows about a connection. Reading it sends nothing.

use std::time::Duration;

use socket2::Socket;

/// A connection as its TCP stack sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Path {
    /// Time from sending a packet to its confirmation.
    pub round_trip: Duration,
    /// Bytes the other device has not confirmed.
    pub waiting: u64,
    /// Changes whenever anything arrives from the other device.
    pub heard: u64,
}

/// `None` where the system does not say.
pub fn look(socket: &Socket) -> Option<Path> { system::look(socket) }

/// Keeps the pauses between repeated attempts to send short. They normally double up to
/// two minutes, so a connection could stay silent long after the signal is back.
pub fn retry_within(socket: &Socket, longest: Duration) { system::retry_within(socket, longest); }

/// Whether [`retry_within`] works here.
pub fn retries_fast() -> bool { cfg!(any(target_os = "linux", target_os = "android")) && system::RETRIES_FAST.load(std::sync::atomic::Ordering::Relaxed) }

#[cfg(any(target_os = "linux", target_os = "android"))]
mod system {
    use std::os::fd::AsRawFd;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// Since Linux 6.15.
    const TCP_RTO_MAX_MS: libc::c_int = 44;
    const GIVE_UP: Duration = Duration::from_secs(600);
    pub static RETRIES_FAST: AtomicBool = AtomicBool::new(false);

    pub fn look(socket: &Socket) -> Option<Path> {
        // The start of the kernel's `struct tcp_info`, which only ever grows at its end.
        let mut info = [0u64; 17];
        let mut length = std::mem::size_of_val(&info) as libc::socklen_t;
        // SAFETY: the kernel writes at most `length` bytes into `info`.
        let done = unsafe { libc::getsockopt(socket.as_raw_fd(), libc::IPPROTO_TCP, libc::TCP_INFO, info.as_mut_ptr().cast(), &mut length) };
        if done != 0 || (length as usize) < std::mem::size_of_val(&info) { return None; }
        let mut waiting: libc::c_int = 0;
        // SAFETY: TIOCOUTQ writes one int.
        if unsafe { libc::ioctl(socket.as_raw_fd(), libc::TIOCOUTQ as _, &mut waiting) } != 0 { return None; }
        let bytes = |at: usize| u32::from_ne_bytes(info[at / 8].to_ne_bytes()[at % 8..at % 8 + 4].try_into().expect("four bytes"));
        let (rtt, bytes_acked, bytes_received) = (bytes(68), info[15], info[16]);
        Some(Path { round_trip: Duration::from_micros(rtt.into()), waiting: waiting.max(0) as u64, heard: bytes_acked.wrapping_add(bytes_received) })
    }

    pub fn retry_within(socket: &Socket, longest: Duration) {
        let milliseconds = longest.as_millis().clamp(1000, 120_000) as libc::c_int;
        // SAFETY: the option takes one int.
        let done = unsafe { libc::setsockopt(socket.as_raw_fd(), libc::IPPROTO_TCP, TCP_RTO_MAX_MS, (&raw const milliseconds).cast(), std::mem::size_of_val(&milliseconds) as libc::socklen_t) };
        if done != 0 { return; }
        RETRIES_FAST.store(true, Ordering::Relaxed);
        // Linux counts attempts and would otherwise give up after some twenty seconds.
        let _ = socket.set_tcp_user_timeout(Some(GIVE_UP));
    }
}

#[cfg(target_vendor = "apple")]
mod system {
    use std::os::fd::AsRawFd;
    use std::sync::atomic::AtomicBool;

    use super::*;

    pub static RETRIES_FAST: AtomicBool = AtomicBool::new(false);

    pub fn look(socket: &Socket) -> Option<Path> {
        // SAFETY: the structure holds only numbers.
        let mut info: libc::tcp_connection_info = unsafe { std::mem::zeroed() };
        let mut length = std::mem::size_of_val(&info) as libc::socklen_t;
        // SAFETY: the kernel writes at most `length` bytes into `info`.
        let done = unsafe { libc::getsockopt(socket.as_raw_fd(), libc::IPPROTO_TCP, libc::TCP_CONNECTION_INFO, (&raw mut info).cast(), &mut length) };
        if done != 0 { return None; }
        let waiting = u64::from(info.tcpi_snd_sbbytes);
        // macOS counts traffic only while `net.statistics` is on. Without it, the bytes still
        // waiting say whether something was confirmed. Sending more changes them as well, which
        // only starts the wait for an answer again.
        let counted = info.tcpi_rxbytes.wrapping_add(info.tcpi_txbytes) > 0;
        Some(Path {
            round_trip: Duration::from_millis(info.tcpi_srtt.into()), waiting,
            heard: if counted { info.tcpi_rxbytes.wrapping_add(info.tcpi_txbytes.saturating_sub(waiting)) } else { waiting },
        })
    }

    pub fn retry_within(_: &Socket, _: Duration) {}
}

#[cfg(windows)]
mod system {
    use std::os::windows::io::AsRawSocket;
    use std::sync::atomic::AtomicBool;

    use windows::Win32::Networking::WinSock::{WSAIoctl, SIO_TCP_INFO, SOCKET, TCP_INFO_v0};

    use super::*;

    pub static RETRIES_FAST: AtomicBool = AtomicBool::new(false);

    pub fn look(socket: &Socket) -> Option<Path> {
        let version = 0u32;
        let mut info = TCP_INFO_v0::default();
        let mut length = 0u32;
        // SAFETY: both buffers outlive the call and their sizes are given.
        let done = unsafe {
            WSAIoctl(SOCKET(socket.as_raw_socket() as usize), SIO_TCP_INFO, Some((&raw const version).cast()), 4,
                Some((&raw mut info).cast()), std::mem::size_of_val(&info) as u32, &mut length, None, None)
        };
        if done != 0 { return None; }
        let waiting = u64::from(info.BytesInFlight);
        Some(Path {
            round_trip: Duration::from_micros(info.RttUs.into()), waiting,
            heard: info.BytesIn.wrapping_add(info.BytesOut.saturating_sub(waiting)),
        })
    }

    pub fn retry_within(_: &Socket, _: Duration) {}
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    use super::*;

    #[test]
    fn sees_what_a_connection_did() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut far, _) = listener.accept().unwrap();
        let socket = Socket::from(near.try_clone().unwrap());
        retry_within(&socket, Duration::from_secs(2));
        let before = look(&socket).expect("the system describes connections");
        near.set_nonblocking(true).unwrap();
        let settle = || { let mut last = look(&socket).unwrap(); loop { std::thread::sleep(Duration::from_millis(40)); let now = look(&socket).unwrap(); if (now.waiting, now.heard) == (last.waiting, last.heard) { return now; } last = now; } };
        // Until the other side takes no more in without reading. Its buffer grows for a while.
        let (mut sent, mut stuck) = (0, before);
        for _ in 0..200 {
            while let Ok(more) = near.write(&[7; 65536]) { sent += more; }
            stuck = settle();
            // Windows only counts what is on its way, which is nothing by then.
            if stuck.waiting > 0 || cfg!(windows) { break; }
        }
        assert!(stuck.waiting > 0 || cfg!(windows), "{sent} bytes, {before:?} {stuck:?}");
        assert_ne!(stuck.heard, before.heard, "a part was confirmed");
        far.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        far.read_exact(&mut vec![0; sent]).unwrap();
        let after = settle();
        assert_eq!(after.waiting, 0);
        assert!(after.heard != stuck.heard || stuck.waiting == 0, "the rest was confirmed: {stuck:?} {after:?}");
        assert!(after.round_trip < Duration::from_secs(1));
    }
}
