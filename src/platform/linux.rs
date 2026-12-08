use super::{Listener, TerminationError};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::path::Path;

pub const SUPPORTS_GRACEFUL_TERMINATION: bool = true;

const SIGTERM: i32 = 15;
const SIGKILL: i32 = 9;
const ESRCH: i32 = 3;

#[derive(Debug)]
struct SocketEntry {
    inode: u64,
    address: SocketAddr,
}

pub fn listeners(ports: &BTreeSet<u16>) -> io::Result<Vec<Listener>> {
    collect(Some(ports), true)
}

pub fn all_listeners() -> io::Result<Vec<Listener>> {
    collect(None, false)
}

fn collect(ports: Option<&BTreeSet<u16>>, fail_closed: bool) -> io::Result<Vec<Listener>> {
    let mut sockets = read_sockets("/proc/net/tcp", false, ports)?;
    match read_sockets("/proc/net/tcp6", true, ports) {
        Ok(mut ipv6) => sockets.append(&mut ipv6),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    if sockets.is_empty() {
        return Ok(Vec::new());
    }

    let sockets_by_inode: HashMap<u64, SocketAddr> = sockets
        .iter()
        .map(|socket| (socket.inode, socket.address))
        .collect();

    let mut addresses_by_pid: BTreeMap<u32, BTreeSet<SocketAddr>> = BTreeMap::new();
    let mut matched_inodes = BTreeSet::new();

    let proc_entries = fs::read_dir("/proc").map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("could not inspect processes in /proc: {error}"),
        )
    })?;

    for entry in proc_entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|value| value.parse::<u32>().ok())
        else {
            continue;
        };

        let fd_entries = match fs::read_dir(entry.path().join("fd")) {
            Ok(entries) => entries,
            Err(_) => continue,
        };

        for fd in fd_entries.flatten() {
            let target = match fs::read_link(fd.path()) {
                Ok(target) => target,
                Err(_) => continue,
            };
            let Some(inode) = socket_inode(&target) else {
                continue;
            };
            let Some(address) = sockets_by_inode.get(&inode) else {
                continue;
            };

            addresses_by_pid.entry(pid).or_default().insert(*address);
            matched_inodes.insert(inode);
        }
    }

    // A socket can be visible in /proc/net while its owning process is hidden
    // (for example, a port held by another user without elevated privileges).
    // When the caller is about to terminate the owners, fail closed instead of
    // reporting that the port is free. Listing every listener is best effort.
    if fail_closed {
        let still_present = current_inodes(ports)?;
        if still_present
            .iter()
            .any(|inode| !matched_inodes.contains(inode))
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "a requested TCP port is in use, but its owning process cannot be inspected; \
                 try running with elevated privileges",
            ));
        }
    }

    let mut listeners: Vec<Listener> = addresses_by_pid
        .into_iter()
        .map(|(pid, addresses)| Listener {
            pid,
            process_name: process_name(pid),
            start_time: process_start_time(pid),
            addresses: addresses.into_iter().collect(),
        })
        .collect();
    listeners.sort_by_key(|listener| listener.pid);
    Ok(listeners)
}

fn read_sockets(
    path: &str,
    ipv6: bool,
    ports: Option<&BTreeSet<u16>>,
) -> io::Result<Vec<SocketEntry>> {
    let contents = fs::read_to_string(path)
        .map_err(|error| io::Error::new(error.kind(), format!("could not read {path}: {error}")))?;

    Ok(contents
        .lines()
        .skip(1)
        .filter_map(|line| parse_socket_line(line, ipv6, ports))
        .collect())
}

fn parse_socket_line(line: &str, ipv6: bool, ports: Option<&BTreeSet<u16>>) -> Option<SocketEntry> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 10 || fields[3] != "0A" {
        return None;
    }

    let (address_hex, port_hex) = fields[1].rsplit_once(':')?;
    let local_port = u16::from_str_radix(port_hex, 16).ok()?;
    if let Some(ports) = ports {
        if !ports.contains(&local_port) {
            return None;
        }
    }

    let address = if ipv6 {
        let mut bytes = decode_hex::<16>(address_hex)?;
        for word in bytes.chunks_exact_mut(4) {
            word.reverse();
        }
        SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::from(bytes), local_port, 0, 0))
    } else {
        let mut bytes = decode_hex::<4>(address_hex)?;
        bytes.reverse();
        SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::from(bytes), local_port))
    };

    let inode = fields[9].parse::<u64>().ok()?;
    if inode == 0 {
        return None;
    }

    Some(SocketEntry { inode, address })
}

fn decode_hex<const N: usize>(value: &str) -> Option<[u8; N]> {
    if !value.is_ascii() || value.len() != N * 2 {
        return None;
    }

    let mut bytes = [0u8; N];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

fn socket_inode(path: &Path) -> Option<u64> {
    let value = path.to_str()?;
    value
        .strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

fn current_inodes(ports: Option<&BTreeSet<u16>>) -> io::Result<BTreeSet<u64>> {
    let mut inodes = BTreeSet::new();
    for (path, ipv6) in [("/proc/net/tcp", false), ("/proc/net/tcp6", true)] {
        match read_sockets(path, ipv6, ports) {
            Ok(sockets) => inodes.extend(sockets.into_iter().map(|socket| socket.inode)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(inodes)
}

fn process_name(pid: u32) -> Option<String> {
    let value = fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    let name = value.trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn process_start_time(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_start_time(&stat)
}

/// Extracts field 22 (`starttime`) from a `/proc/<pid>/stat` line.
///
/// The second field is the command name in parentheses and may itself contain
/// spaces and parentheses, so parsing starts after the last `)`.
fn parse_start_time(stat: &str) -> Option<u64> {
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(19)?.parse().ok()
}

pub fn is_system_pid(pid: u32) -> bool {
    pid <= 1
}

pub fn excluded_tcp_ranges() -> Vec<(u16, u16)> {
    Vec::new()
}

pub fn hints(listener: &Listener) -> Vec<String> {
    let name = listener.name().to_ascii_lowercase();

    if is_container_proxy(&name) {
        return vec![
            "this port is published by a container runtime; stop the container or compose \
             stack instead of the proxy process"
                .to_string(),
        ];
    }

    if listener.pid == 1 {
        return vec![
            "PID 1 holds this port; it is usually a systemd socket unit. Find it with \
             `systemctl list-sockets` instead of killing PID 1"
                .to_string(),
        ];
    }

    match systemd_unit(listener.pid) {
        Some((unit, user)) => vec![format!(
            "this port is managed by systemd unit {unit}; stop it with `systemctl {}stop {unit}`",
            if user { "--user " } else { "" }
        )],
        None => Vec::new(),
    }
}

fn is_container_proxy(name: &str) -> bool {
    matches!(
        name,
        "docker-proxy" | "containerd-shim" | "rootlesskit" | "podman" | "conmon"
    )
}

fn systemd_unit(pid: u32) -> Option<(String, bool)> {
    let cgroup = fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    parse_systemd_unit(&cgroup)
}

fn parse_systemd_unit(cgroup: &str) -> Option<(String, bool)> {
    for line in cgroup.lines() {
        let Some(path) = line.splitn(3, ':').nth(2) else {
            continue;
        };

        for component in path.rsplit('/') {
            if component.ends_with(".service") || component.ends_with(".socket") {
                let user = path.contains("/user.slice/") || path.contains("user@");
                return Some((component.to_string(), user));
            }
        }
    }

    None
}

pub fn terminate(pid: u32, start_time: Option<u64>) -> Result<(), TerminationError> {
    verify_identity(pid, start_time)?;
    send_signal(pid, SIGTERM).map_err(map_signal_error)
}

pub fn force_terminate(pid: u32, start_time: Option<u64>) -> Result<(), TerminationError> {
    verify_identity(pid, start_time)?;
    send_signal(pid, SIGKILL).map_err(map_signal_error)
}

fn verify_identity(pid: u32, start_time: Option<u64>) -> Result<(), TerminationError> {
    let Some(expected) = start_time else {
        return Ok(());
    };

    match process_start_time(pid) {
        Some(current) if current == expected => Ok(()),
        Some(_) => Err(TerminationError::IdentityChanged),
        None if Path::new(&format!("/proc/{pid}")).exists() => Err(TerminationError::Failed(
            io::Error::other("could not verify the process identity"),
        )),
        None => Err(TerminationError::NotFound),
    }
}

fn map_signal_error(error: io::Error) -> TerminationError {
    if error.kind() == io::ErrorKind::NotFound {
        TerminationError::NotFound
    } else {
        TerminationError::Failed(error)
    }
}

fn send_signal(pid: u32, signal: i32) -> io::Result<()> {
    let pid = i32::try_from(pid)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid process ID"))?;

    // SAFETY: kill(2) is called with a validated PID and a known signal number.
    // A failure is reported through errno.
    if unsafe { kill(pid, signal) } == 0 {
        return Ok(());
    }

    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ESRCH) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "process no longer exists",
        ));
    }
    Err(error)
}

extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    const TCP_HEADER: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";

    fn ports(values: &[u16]) -> BTreeSet<u16> {
        values.iter().copied().collect()
    }

    fn tcp_line(local: &str, state: &str, inode: &str) -> String {
        format!(
            "   0: {local} 00000000:0000 {state} 00000000:00000000 00:00000000 00000000     0        0 {inode} 1 0000000000000000 100 0 0 10 0\n"
        )
    }

    #[test]
    fn parses_ipv4_listener() {
        let line = tcp_line("0100007F:1F90", "0A", "12345");
        let entry =
            parse_socket_line(&line, false, Some(&ports(&[8080]))).expect("socket should parse");
        assert_eq!(entry.inode, 12345);
        assert_eq!(entry.address, "127.0.0.1:8080".parse().unwrap());
    }

    #[test]
    fn parses_wildcard_ipv4_listener() {
        let line = tcp_line("00000000:0050", "0A", "7");
        let entry =
            parse_socket_line(&line, false, Some(&ports(&[80]))).expect("socket should parse");
        assert_eq!(entry.address, "0.0.0.0:80".parse().unwrap());
    }

    #[test]
    fn parses_ipv6_loopback_listener() {
        let line = tcp_line("00000000000000000000000001000000:1F90", "0A", "99");
        let entry =
            parse_socket_line(&line, true, Some(&ports(&[8080]))).expect("socket should parse");
        assert_eq!(entry.address, "[::1]:8080".parse().unwrap());
    }

    #[test]
    fn ignores_non_listeners_and_other_ports() {
        let established = tcp_line("0100007F:1F90", "01", "1");
        let other_port = tcp_line("0100007F:0050", "0A", "2");
        assert!(parse_socket_line(&established, false, Some(&ports(&[8080]))).is_none());
        assert!(parse_socket_line(&other_port, false, Some(&ports(&[8080]))).is_none());
    }

    #[test]
    fn accepts_any_port_without_a_filter() {
        let line = tcp_line("0100007F:1F90", "0A", "1");
        let entry = parse_socket_line(&line, false, None).expect("socket should parse");
        assert_eq!(entry.address, "127.0.0.1:8080".parse().unwrap());
    }

    #[test]
    fn skips_malformed_lines() {
        assert!(parse_socket_line("", false, None).is_none());
        assert!(parse_socket_line("not a proc line", false, None).is_none());
        let bad_hex = tcp_line("ZZZZZZZZ:1F90", "0A", "1");
        assert!(parse_socket_line(&bad_hex, false, None).is_none());
        let zero_inode = tcp_line("0100007F:1F90", "0A", "0");
        assert!(parse_socket_line(&zero_inode, false, None).is_none());
    }

    #[test]
    fn reads_only_the_requested_port_from_a_table() {
        let contents = format!(
            "{TCP_HEADER}{}{}{}",
            tcp_line("0100007F:1F90", "0A", "11"),
            tcp_line("0100007F:0050", "0A", "22"),
            tcp_line("0100007F:1F90", "01", "33"),
        );
        let path =
            std::env::temp_dir().join(format!("killport-proc-test-{}-{}", std::process::id(), 1));
        fs::write(&path, contents).unwrap();
        let sockets = read_sockets(path.to_str().unwrap(), false, Some(&ports(&[8080]))).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(sockets.len(), 1);
        assert_eq!(sockets[0].inode, 11);
    }

    #[test]
    fn reads_every_port_without_a_filter() {
        let contents = format!(
            "{TCP_HEADER}{}{}",
            tcp_line("0100007F:1F90", "0A", "11"),
            tcp_line("0100007F:0050", "0A", "22"),
        );
        let path =
            std::env::temp_dir().join(format!("killport-proc-test-{}-{}", std::process::id(), 2));
        fs::write(&path, contents).unwrap();
        let sockets = read_sockets(path.to_str().unwrap(), false, None).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(sockets.len(), 2);
    }

    #[test]
    fn extracts_socket_inodes() {
        assert_eq!(socket_inode(Path::new("socket:[1234]")), Some(1234));
        assert_eq!(socket_inode(Path::new("/tmp/file")), None);
        assert_eq!(socket_inode(Path::new("socket:[nope]")), None);
    }

    #[test]
    fn parses_process_start_time() {
        fn stat_line(comm: &str, start_time: u64) -> String {
            format!("123 ({comm}) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 {start_time} 0 0")
        }

        assert_eq!(parse_start_time(&stat_line("node", 4242)), Some(4242));
        assert_eq!(parse_start_time(&stat_line("a b (c)", 777)), Some(777));
        assert_eq!(parse_start_time("garbage"), None);
        assert_eq!(parse_start_time("1 (x) S 1 2"), None);
    }

    #[test]
    fn protects_pid_one() {
        assert!(is_system_pid(0));
        assert!(is_system_pid(1));
        assert!(!is_system_pid(2));
    }

    #[test]
    fn verifies_process_identity() {
        let pid = std::process::id();
        let start = process_start_time(pid).expect("current process stat should be readable");

        assert!(verify_identity(pid, Some(start)).is_ok());
        assert!(matches!(
            verify_identity(pid, Some(start + 1)),
            Err(TerminationError::IdentityChanged)
        ));
        assert!(verify_identity(pid, None).is_ok());
        assert!(matches!(
            verify_identity(u32::MAX, Some(1)),
            Err(TerminationError::NotFound)
        ));
    }

    #[test]
    fn parses_systemd_units() {
        assert_eq!(
            parse_systemd_unit("0::/system.slice/nginx.service\n"),
            Some(("nginx.service".to_string(), false))
        );
        assert_eq!(
            parse_systemd_unit("1:name=systemd:/system.slice/ssh.service\n"),
            Some(("ssh.service".to_string(), false))
        );
        assert_eq!(
            parse_systemd_unit(
                "0::/user.slice/user-1000.slice/user@1000.service/app.slice/dev.service\n"
            ),
            Some(("dev.service".to_string(), true))
        );
        assert_eq!(
            parse_systemd_unit("0::/system.slice/thing.socket\n"),
            Some(("thing.socket".to_string(), false))
        );
        assert_eq!(parse_systemd_unit("0::/init.scope\n"), None);
    }

    #[test]
    fn recognizes_container_proxies() {
        assert!(is_container_proxy("docker-proxy"));
        assert!(is_container_proxy("containerd-shim"));
        assert!(!is_container_proxy("nginx"));
    }
}
