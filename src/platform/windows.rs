#![allow(non_snake_case)]

use super::{Listener, TerminationError};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_void, OsString};
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::process::Command;
use std::ptr::null_mut;
use std::slice;

type Bool = i32;
type Dword = u32;
type Handle = *mut c_void;
type Pvoid = *mut c_void;
type Ulong = u32;

const AF_INET: u32 = 2;
const AF_INET6: u32 = 23;
const TCP_TABLE_OWNER_PID_LISTENER: i32 = 3;

const ERROR_SUCCESS: u32 = 0;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_NOT_SUPPORTED: u32 = 50;

const FALSE: Bool = 0;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROCESS_TERMINATE: u32 = 0x0001;

const IPV4_ROW_SIZE: usize = 24;
const IPV6_ROW_SIZE: usize = 56;
const MAX_TABLE_BYTES: usize = 64 * 1024 * 1024;

pub const SUPPORTS_GRACEFUL_TERMINATION: bool = false;

#[link(name = "iphlpapi")]
extern "system" {
    fn GetExtendedTcpTable(
        tcp_table: Pvoid,
        size: *mut Dword,
        order: Bool,
        address_family: Ulong,
        table_class: i32,
        reserved: Ulong,
    ) -> Dword;
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(desired_access: Dword, inherit_handle: Bool, process_id: Dword) -> Handle;
    fn TerminateProcess(process: Handle, exit_code: u32) -> Bool;
    fn CloseHandle(object: Handle) -> Bool;
    fn QueryFullProcessImageNameW(
        process: Handle,
        flags: Dword,
        exe_name: *mut u16,
        size: *mut Dword,
    ) -> Bool;
    fn GetProcessTimes(
        process: Handle,
        creation_time: *mut FileTime,
        exit_time: *mut FileTime,
        kernel_time: *mut FileTime,
        user_time: *mut FileTime,
    ) -> Bool;
}

#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

struct OwnedHandle(Handle);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by OpenProcess and is owned here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn listeners(ports: &BTreeSet<u16>) -> io::Result<Vec<Listener>> {
    collect(Some(ports))
}

pub fn all_listeners() -> io::Result<Vec<Listener>> {
    collect(None)
}

fn collect(ports: Option<&BTreeSet<u16>>) -> io::Result<Vec<Listener>> {
    let ipv4 = query_table(AF_INET)?;
    let ipv4_rows = parse_ipv4_table(&ipv4, ports)?;

    let ipv6 = match query_table(AF_INET6) {
        Ok(table) => table,
        Err(error) if error.raw_os_error() == Some(ERROR_NOT_SUPPORTED as i32) => Vec::new(),
        Err(error) => return Err(error),
    };
    let ipv6_rows = parse_ipv6_table(&ipv6, ports)?;

    let mut addresses_by_pid: BTreeMap<u32, BTreeSet<SocketAddr>> = BTreeMap::new();
    for (pid, address) in ipv4_rows.into_iter().chain(ipv6_rows) {
        addresses_by_pid.entry(pid).or_default().insert(address);
    }

    Ok(addresses_by_pid
        .into_iter()
        .map(|(pid, addresses)| {
            let info = process_info(pid);
            Listener {
                pid,
                process_name: info.name,
                start_time: info.start_time,
                addresses: addresses.into_iter().collect(),
            }
        })
        .collect())
}

fn query_table(address_family: u32) -> io::Result<Vec<u8>> {
    let mut size = 0u32;
    // SAFETY: a null table with a zero size is the documented sizing query.
    let result = unsafe {
        GetExtendedTcpTable(
            null_mut(),
            &mut size,
            FALSE,
            address_family,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };

    if result != ERROR_SUCCESS && result != ERROR_INSUFFICIENT_BUFFER {
        return Err(io::Error::from_raw_os_error(result as i32));
    }

    if size == 0 {
        return Ok(Vec::new());
    }

    for _ in 0..3 {
        if size as usize > MAX_TABLE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("TCP table is unexpectedly large ({size} bytes)"),
            ));
        }

        // Use u32 storage so the table buffer satisfies the API's alignment.
        let words = (size as usize).div_ceil(4);
        let mut buffer = vec![0u32; words];
        let mut buffer_size = (words * 4) as u32;

        // SAFETY: buffer is valid for buffer_size bytes and the size argument
        // describes that allocation. The returned size is bounded below.
        let result = unsafe {
            GetExtendedTcpTable(
                buffer.as_mut_ptr().cast(),
                &mut buffer_size,
                FALSE,
                address_family,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };

        if result == ERROR_SUCCESS {
            let length = (buffer_size as usize).min(words * 4);
            // SAFETY: the allocation contains words * 4 initialized bytes.
            let bytes = unsafe { slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), length) };
            return Ok(bytes.to_vec());
        }

        if result != ERROR_INSUFFICIENT_BUFFER {
            return Err(io::Error::from_raw_os_error(result as i32));
        }
        size = buffer_size;
    }

    Err(io::Error::other(
        "could not obtain the Windows TCP listener table",
    ))
}

fn parse_ipv4_table(
    table: &[u8],
    ports: Option<&BTreeSet<u16>>,
) -> io::Result<Vec<(u32, SocketAddr)>> {
    let count = row_count(table, IPV4_ROW_SIZE)?;
    let mut rows = Vec::with_capacity(count);

    for index in 0..count {
        let row = &table[4 + index * IPV4_ROW_SIZE..4 + (index + 1) * IPV4_ROW_SIZE];
        let local_port = u16::from_be_bytes([row[8], row[9]]);
        if let Some(ports) = ports {
            if !ports.contains(&local_port) {
                continue;
            }
        }

        let address = Ipv4Addr::new(row[4], row[5], row[6], row[7]);
        let pid = read_u32(row, 20)?;
        rows.push((pid, SocketAddr::V4(SocketAddrV4::new(address, local_port))));
    }

    Ok(rows)
}

fn parse_ipv6_table(
    table: &[u8],
    ports: Option<&BTreeSet<u16>>,
) -> io::Result<Vec<(u32, SocketAddr)>> {
    let count = row_count(table, IPV6_ROW_SIZE)?;
    let mut rows = Vec::with_capacity(count);

    for index in 0..count {
        let row = &table[4 + index * IPV6_ROW_SIZE..4 + (index + 1) * IPV6_ROW_SIZE];
        let local_port = u16::from_be_bytes([row[20], row[21]]);
        if let Some(ports) = ports {
            if !ports.contains(&local_port) {
                continue;
            }
        }

        let address = Ipv6Addr::from(
            <[u8; 16]>::try_from(&row[..16]).expect("IPv6 address has a fixed length"),
        );
        let scope_id = read_u32(row, 16)?;
        let pid = read_u32(row, 52)?;
        rows.push((
            pid,
            SocketAddr::V6(SocketAddrV6::new(address, local_port, 0, scope_id)),
        ));
    }

    Ok(rows)
}

fn row_count(table: &[u8], row_size: usize) -> io::Result<usize> {
    let count = read_u32(table, 0)? as usize;
    let available = table.len().saturating_sub(4) / row_size;
    if count > available {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "truncated Windows TCP listener table",
        ));
    }
    Ok(count)
}

fn read_u32(bytes: &[u8], offset: usize) -> io::Result<u32> {
    let value = bytes.get(offset..offset + 4).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "truncated Windows TCP listener table",
        )
    })?;
    Ok(u32::from_ne_bytes([value[0], value[1], value[2], value[3]]))
}

fn open_process(access: u32, pid: u32) -> io::Result<OwnedHandle> {
    // pid 0 is the Windows idle process. Opening it is invalid and must never
    // reach TerminateProcess.
    if pid == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid process ID 0",
        ));
    }

    // SAFETY: OpenProcess has no pointer arguments and returns either a valid
    // handle or null.
    let handle = unsafe { OpenProcess(access, FALSE, pid) };
    if handle.is_null() {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "process no longer exists",
            ));
        }
        return Err(error);
    }
    Ok(OwnedHandle(handle))
}

struct ProcessInfo {
    name: Option<String>,
    start_time: Option<u64>,
}

fn process_info(pid: u32) -> ProcessInfo {
    let Ok(process) = open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid) else {
        return ProcessInfo {
            name: None,
            start_time: None,
        };
    };

    ProcessInfo {
        name: query_name(&process),
        start_time: process_start_time(process.0),
    }
}

fn query_name(process: &OwnedHandle) -> Option<String> {
    let mut buffer = vec![0u16; 32_768];
    let mut length = buffer.len() as u32;

    // SAFETY: buffer is writable for length UTF-16 units.
    if unsafe { QueryFullProcessImageNameW(process.0, 0, buffer.as_mut_ptr(), &mut length) } == 0 {
        return None;
    }

    let length = (length as usize).min(buffer.len());
    let path = OsString::from_wide(&buffer[..length]);
    Path::new(&path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .or_else(|| Some(path.to_string_lossy().into_owned()))
}

fn process_start_time(process: Handle) -> Option<u64> {
    let mut creation = FileTime::default();
    let mut exit = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();

    // SAFETY: the handle was opened with PROCESS_QUERY_LIMITED_INFORMATION and
    // all four FILETIME pointers are valid for writes.
    if unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
        return None;
    }

    Some((u64::from(creation.high) << 32) | u64::from(creation.low))
}

pub fn is_system_pid(pid: u32) -> bool {
    pid <= 4
}

pub fn hints(listener: &Listener) -> Vec<String> {
    match forwarding_hint(listener.name()) {
        Some(hint) => vec![hint.to_string()],
        None => Vec::new(),
    }
}

fn forwarding_hint(name: &str) -> Option<&'static str> {
    const WSL: &[&str] = &["wslrelay.exe", "wslhost.exe", "wslservice.exe"];
    const DOCKER: &[&str] = &[
        "com.docker.backend",
        "com.docker.backend.exe",
        "dockerd.exe",
        "docker-proxy.exe",
        "vpnkit.exe",
    ];

    let name = name.to_ascii_lowercase();
    let name = name.as_str();

    if WSL.contains(&name) {
        Some(
            "this port is forwarded by WSL; run killport inside the WSL distribution, or stop \
             the application there",
        )
    } else if DOCKER.contains(&name) {
        Some(
            "this port is published by Docker; stop the container or compose stack instead of \
             the forwarding process",
        )
    } else if name == "svchost.exe" {
        Some("this port is held by a Windows service; stop the service instead of its host process")
    } else {
        None
    }
}

pub fn excluded_tcp_ranges() -> Vec<(u16, u16)> {
    let mut ranges = Vec::new();
    for family in ["ipv4", "ipv6"] {
        ranges.extend(excluded_ranges_for(family));
    }
    ranges.sort_unstable();
    ranges.dedup();
    ranges
}

fn excluded_ranges_for(family: &str) -> Vec<(u16, u16)> {
    let Ok(output) = Command::new("netsh")
        .args([
            "interface",
            family,
            "show",
            "excludedportrange",
            "protocol=tcp",
        ])
        .output()
    else {
        return Vec::new();
    };

    if !output.status.success() {
        return Vec::new();
    }

    parse_excluded_ranges(&String::from_utf8_lossy(&output.stdout))
}

fn parse_excluded_ranges(output: &str) -> Vec<(u16, u16)> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let start = fields.next()?.parse::<u16>().ok()?;
            let end = fields.next()?.parse::<u16>().ok()?;
            if start > end {
                return None;
            }
            Some((start, end))
        })
        .collect()
}

pub fn terminate(pid: u32, start_time: Option<u64>) -> Result<(), TerminationError> {
    let process = open_for_termination(pid, start_time.is_some())?;

    if let Some(expected) = start_time {
        match process_start_time(process.0) {
            Some(current) if current == expected => {}
            Some(_) => return Err(TerminationError::IdentityChanged),
            None => {
                return Err(TerminationError::Failed(io::Error::other(
                    "could not verify the process identity",
                )))
            }
        }
    }

    // SAFETY: the handle was opened with PROCESS_TERMINATE and is valid for
    // this call.
    if unsafe { TerminateProcess(process.0, 1) } == 0 {
        return Err(TerminationError::Failed(io::Error::last_os_error()));
    }
    Ok(())
}

pub fn force_terminate(pid: u32, start_time: Option<u64>) -> Result<(), TerminationError> {
    terminate(pid, start_time)
}

fn open_for_termination(pid: u32, verify: bool) -> Result<OwnedHandle, TerminationError> {
    let access = if verify {
        PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION
    } else {
        PROCESS_TERMINATE
    };

    match open_process(access, pid) {
        Ok(process) => Ok(process),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(TerminationError::NotFound),
        Err(error) => Err(TerminationError::Failed(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ports(values: &[u16]) -> BTreeSet<u16> {
        values.iter().copied().collect()
    }

    fn ipv4_table(rows: &[(Ipv4Addr, u16, u32)]) -> Vec<u8> {
        let mut table = Vec::with_capacity(4 + rows.len() * IPV4_ROW_SIZE);
        table.extend((rows.len() as u32).to_ne_bytes());
        for (address, port, pid) in rows {
            table.extend(2u32.to_ne_bytes()); // MIB_TCP_STATE_LISTEN
            table.extend(address.octets());
            table.extend(port.to_be_bytes());
            table.extend([0u8, 0u8]);
            table.extend([0u8; 4]);
            table.extend([0u8; 2]);
            table.extend([0u8; 2]);
            table.extend(pid.to_ne_bytes());
        }
        table
    }

    fn ipv6_table(rows: &[(Ipv6Addr, u16, u32)]) -> Vec<u8> {
        let mut table = Vec::with_capacity(4 + rows.len() * IPV6_ROW_SIZE);
        table.extend((rows.len() as u32).to_ne_bytes());
        for (address, port, pid) in rows {
            table.extend(address.octets());
            table.extend(0u32.to_ne_bytes()); // scope id
            table.extend(port.to_be_bytes());
            table.extend([0u8, 0u8]);
            table.extend([0u8; 16]);
            table.extend(0u32.to_ne_bytes()); // remote scope id
            table.extend([0u8; 2]);
            table.extend([0u8; 2]);
            table.extend(2u32.to_ne_bytes()); // state
            table.extend(pid.to_ne_bytes());
        }
        table
    }

    #[test]
    fn parses_ipv4_listener_table() {
        let table = ipv4_table(&[
            (Ipv4Addr::LOCALHOST, 8080, 1234),
            (Ipv4Addr::UNSPECIFIED, 80, 4321),
            (Ipv4Addr::new(192, 168, 1, 10), 8080, 99),
        ]);
        let selected = ports(&[8080]);
        let rows = parse_ipv4_table(&table, Some(&selected)).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], (1234, "127.0.0.1:8080".parse().unwrap()));
        assert_eq!(rows[1], (99, "192.168.1.10:8080".parse().unwrap()));
    }

    #[test]
    fn parses_ipv6_listener_table() {
        let table = ipv6_table(&[(Ipv6Addr::LOCALHOST, 8080, 1234)]);
        let selected = ports(&[8080]);
        let rows = parse_ipv6_table(&table, Some(&selected)).unwrap();
        assert_eq!(rows, vec![(1234, "[::1]:8080".parse().unwrap())]);
    }

    #[test]
    fn filters_other_ports() {
        let selected = ports(&[8080]);
        let ipv4 = ipv4_table(&[(Ipv4Addr::LOCALHOST, 80, 1234)]);
        assert!(parse_ipv4_table(&ipv4, Some(&selected)).unwrap().is_empty());

        let ipv6 = ipv6_table(&[(Ipv6Addr::LOCALHOST, 80, 1234)]);
        assert!(parse_ipv6_table(&ipv6, Some(&selected)).unwrap().is_empty());
    }

    #[test]
    fn accepts_every_port_without_a_filter() {
        let table = ipv4_table(&[
            (Ipv4Addr::LOCALHOST, 8080, 1234),
            (Ipv4Addr::LOCALHOST, 80, 4321),
        ]);
        let rows = parse_ipv4_table(&table, None).unwrap();
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn rejects_truncated_tables() {
        let selected = ports(&[8080]);
        let table = ipv4_table(&[(Ipv4Addr::LOCALHOST, 8080, 1234)]);
        assert!(parse_ipv4_table(&table[..10], Some(&selected)).is_err());
        assert!(parse_ipv4_table(&[], Some(&selected)).is_err());
    }

    #[test]
    fn system_processes_are_protected() {
        assert!(is_system_pid(0));
        assert!(is_system_pid(4));
        assert!(!is_system_pid(42));
    }

    #[test]
    fn detects_a_reused_pid() {
        let pid = std::process::id();
        let info = process_info(pid);
        assert!(
            info.start_time.is_some(),
            "own process should expose a start time"
        );
        assert!(matches!(
            terminate(pid, Some(0)),
            Err(TerminationError::IdentityChanged)
        ));
    }

    #[test]
    fn parses_excluded_port_ranges() {
        let output = "\
Protocol tcp Port Exclusion Ranges

Start Port    End Port
----------    --------
      5000        5009
     50000       50059     *

* - Administered port exclusions.
";

        assert_eq!(
            parse_excluded_ranges(output),
            vec![(5000, 5009), (50000, 50059)]
        );
        assert!(parse_excluded_ranges("Protocol tcp Port Exclusion Ranges").is_empty());
    }

    #[test]
    fn recognizes_forwarding_processes() {
        assert!(forwarding_hint("wslrelay.exe").is_some());
        assert!(forwarding_hint("WSLHost.EXE").is_some());
        assert!(forwarding_hint("com.docker.backend").is_some());
        assert!(forwarding_hint("svchost.exe").is_some());
        assert!(forwarding_hint("node.exe").is_none());
    }
}
