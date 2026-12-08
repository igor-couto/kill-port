use std::io;
use std::net::SocketAddr;

#[derive(Debug, Clone)]
pub struct Listener {
    pub pid: u32,
    pub process_name: Option<String>,
    /// Kernel start time of the process, used to detect a reused PID.
    pub start_time: Option<u64>,
    pub addresses: Vec<SocketAddr>,
}

impl Listener {
    pub fn name(&self) -> &str {
        self.process_name.as_deref().unwrap_or("unknown")
    }

    pub fn ports(&self) -> impl Iterator<Item = u16> + '_ {
        self.addresses.iter().map(SocketAddr::port)
    }

    pub fn holds_port(&self, port: u16) -> bool {
        self.addresses.iter().any(|address| address.port() == port)
    }
}

/// Why a termination request did not reach the process.
#[derive(Debug)]
pub enum TerminationError {
    /// The process no longer exists.
    NotFound,
    /// The PID now belongs to a different process than the one discovered.
    IdentityChanged,
    /// The identity could not be confirmed, or the signal itself failed.
    Failed(io::Error),
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{
    all_listeners, excluded_tcp_ranges, force_terminate, hints, is_system_pid, listeners,
    terminate, SUPPORTS_GRACEFUL_TERMINATION,
};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{
    all_listeners, excluded_tcp_ranges, force_terminate, hints, is_system_pid, listeners,
    terminate, SUPPORTS_GRACEFUL_TERMINATION,
};

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
compile_error!("killport supports only Linux and Windows");
