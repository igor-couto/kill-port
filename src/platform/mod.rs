use std::net::SocketAddr;

#[derive(Debug, Clone)]
pub struct Listener {
    pub pid: u32,
    pub process_name: Option<String>,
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

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{
    all_listeners, force_terminate, is_system_pid, listeners, terminate,
    SUPPORTS_GRACEFUL_TERMINATION,
};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{
    all_listeners, force_terminate, is_system_pid, listeners, terminate,
    SUPPORTS_GRACEFUL_TERMINATION,
};

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
compile_error!("killport supports only Linux and Windows");
