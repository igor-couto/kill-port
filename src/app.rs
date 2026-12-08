use crate::cli::{self, Command, Options};
use crate::json::{self, Value};
use crate::platform::{self, Listener};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{self, Write};
use std::process;
use std::thread;
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(100);
const FORCE_GRACE: Duration = Duration::from_secs(2);

pub fn run<I>(args: I) -> u8
where
    I: IntoIterator<Item = OsString>,
{
    match cli::parse(args) {
        Ok(Command::Help) => {
            print!("{}", cli::help());
            0
        }
        Ok(Command::Version) => {
            println!("{}", cli::version());
            0
        }
        Ok(Command::Run(options)) => execute(options),
        Err(message) => {
            eprintln!("error: {message}");
            eprintln!();
            eprintln!("Usage: killport [OPTIONS] <PORT>...");
            eprintln!();
            eprintln!("For more information, try '--help'.");
            2
        }
    }
}

fn execute(options: Options) -> u8 {
    if options.list {
        execute_list(&options)
    } else {
        execute_kill(&options)
    }
}

fn execute_list(options: &Options) -> u8 {
    let mut listeners = match platform::all_listeners() {
        Ok(listeners) => listeners,
        Err(error) => {
            if options.json {
                println!(
                    "{}",
                    json::render(&list_report(&[], Some(&error.to_string())))
                );
            } else {
                eprintln!("error: could not inspect TCP ports: {error}");
            }
            return 1;
        }
    };
    listeners.sort_by_key(|listener| (listener.ports().min().unwrap_or(0), listener.pid));

    if options.json {
        println!("{}", json::render(&list_report(&listeners, None)));
    } else {
        for listener in &listeners {
            println!("{}", listener_line(listener));
        }
    }

    0
}

fn execute_kill(options: &Options) -> u8 {
    let requested = &options.ports;
    let listeners = match platform::listeners(requested) {
        Ok(listeners) => listeners,
        Err(error) => {
            let message = format!(
                "could not inspect TCP ports {}: {error}",
                format_ports(requested)
            );
            if options.json {
                println!(
                    "{}",
                    json::render(&report_value(&Report {
                        mode: "kill",
                        requested,
                        listeners: &[],
                        hints: &[],
                        skipped: &[],
                        stops: &[],
                        free: &BTreeSet::new(),
                        busy: &BTreeSet::new(),
                        replaced: &BTreeSet::new(),
                        error: Some(&message),
                    }))
                );
            } else {
                eprintln!("error: {message}");
            }
            return 1;
        }
    };

    let busy = held_ports(&listeners);
    let free: BTreeSet<u16> = requested.difference(&busy).copied().collect();
    let hints = if options.quiet {
        Vec::new()
    } else {
        collect_hints(&listeners, &free)
    };

    if listeners.is_empty() {
        if options.json {
            println!(
                "{}",
                json::render(&report_value(&Report {
                    mode: "kill",
                    requested,
                    listeners: &listeners,
                    hints: &hints,
                    skipped: &[],
                    stops: &[],
                    free: requested,
                    busy: &BTreeSet::new(),
                    replaced: &BTreeSet::new(),
                    error: None,
                }))
            );
        } else if !options.quiet {
            println!("{}", already_free_message(requested));
            print_hints(&hints);
        }
        return 0;
    }

    if !options.quiet && !options.json {
        if !free.is_empty() {
            println!("{}", already_free_message(&free));
        }
        print_listener_header(requested, &listeners);
        for listener in &listeners {
            println!("{}", listener_line(listener));
        }
        print_hints(&hints);
    }

    if options.dry_run {
        if options.json {
            println!(
                "{}",
                json::render(&report_value(&Report {
                    mode: "dry_run",
                    requested,
                    listeners: &listeners,
                    hints: &hints,
                    skipped: &[],
                    stops: &[],
                    free: &free,
                    busy: &busy,
                    replaced: &BTreeSet::new(),
                    error: None,
                }))
            );
        } else if !options.quiet {
            println!();
            println!("Dry run: no processes were terminated.");
        }
        return 0;
    }

    let protected = protected_targets(&listeners);
    if let Some((pid, reason)) = protected.first().copied() {
        if !options.skip_protected {
            let message = format!("refusing to terminate PID {pid} because {reason}");
            if options.json {
                println!(
                    "{}",
                    json::render(&report_value(&Report {
                        mode: "kill",
                        requested,
                        listeners: &listeners,
                        hints: &hints,
                        skipped: &[],
                        stops: &[],
                        free: &free,
                        busy: &busy,
                        replaced: &BTreeSet::new(),
                        error: Some(&message),
                    }))
                );
            } else {
                eprintln!("error: {message}.");
            }
            return 1;
        }
    }

    let identities: BTreeMap<u32, Option<u64>> = listeners
        .iter()
        .map(|listener| (listener.pid, listener.start_time))
        .collect();
    let protected_pids: BTreeSet<u32> = protected.iter().map(|(pid, _)| *pid).collect();
    let protected_identities: BTreeMap<u32, Option<u64>> = listeners
        .iter()
        .filter(|listener| protected_pids.contains(&listener.pid))
        .map(|listener| (listener.pid, listener.start_time))
        .collect();
    let targets: BTreeSet<u32> = identities
        .keys()
        .copied()
        .filter(|pid| !protected_pids.contains(pid))
        .collect();

    let streaming = !options.quiet && !options.json;
    let mut stops: Vec<StopResult> = Vec::new();
    let mut skipped: Vec<SkippedTarget> = Vec::new();

    if options.skip_protected {
        for (pid, reason) in &protected {
            let name = listener_name(&listeners, *pid).to_string();
            if streaming {
                println!(
                    "Skipping PID {pid} ({}) because {reason}.",
                    display_name(&name)
                );
            }
            skipped.push(SkippedTarget {
                pid: *pid,
                name,
                reason,
            });
        }
    }

    for pid in &targets {
        let name = listener_name(&listeners, *pid).to_string();
        if streaming {
            print!("Stopping PID {pid} ({})... ", display_name(&name));
            let _ = io::stdout().flush();
        }

        let outcome = classify(platform::terminate(
            *pid,
            identities.get(pid).copied().flatten(),
        ));
        if streaming {
            println!("{}", outcome.label());
        }
        stops.push(StopResult {
            pid: *pid,
            name,
            outcome,
            forced: false,
        });
    }

    let mut state = wait_for_release(requested, &targets, Instant::now() + options.timeout);

    let force_pids: BTreeSet<u32> = match &state {
        WaitState::Listening {
            listeners: remaining,
            replaced,
        } if platform::SUPPORTS_GRACEFUL_TERMINATION => remaining
            .iter()
            .filter(|listener| {
                targets.contains(&listener.pid)
                    && listener.ports().any(|port| !replaced.contains(&port))
            })
            .map(|listener| listener.pid)
            .collect(),
        _ => BTreeSet::new(),
    };

    if !force_pids.is_empty() {
        if streaming {
            if requested.len() == 1 {
                println!(
                    "Port {} is still in use after {}s; forcing termination.",
                    requested.iter().next().expect("port set is not empty"),
                    options.timeout.as_secs()
                );
            } else {
                println!(
                    "Requested ports are still in use after {}s; forcing termination.",
                    options.timeout.as_secs()
                );
            }
        }

        for pid in &force_pids {
            let name = match &state {
                WaitState::Listening { listeners, .. } => listener_name(listeners, *pid),
                _ => "unknown",
            }
            .to_string();

            if streaming {
                print!("Forcing PID {pid} ({})... ", display_name(&name));
                let _ = io::stdout().flush();
            }

            let outcome = classify(platform::force_terminate(
                *pid,
                identities.get(pid).copied().flatten(),
            ));
            if streaming {
                println!("{}", outcome.label());
            }
            stops.push(StopResult {
                pid: *pid,
                name,
                outcome,
                forced: true,
            });
        }

        state = wait_for_release(requested, &targets, Instant::now() + FORCE_GRACE);
    }

    match state {
        WaitState::Released => {
            if options.json {
                println!(
                    "{}",
                    json::render(&report_value(&Report {
                        mode: "kill",
                        requested,
                        listeners: &listeners,
                        hints: &hints,
                        skipped: &skipped,
                        stops: &stops,
                        free: requested,
                        busy: &BTreeSet::new(),
                        replaced: &BTreeSet::new(),
                        error: None,
                    }))
                );
            } else if !options.quiet {
                println!("{}", now_free_message(requested));
            }
            0
        }
        WaitState::Listening {
            listeners: remaining,
            replaced,
        } => {
            let busy = held_ports(&remaining);
            let free: BTreeSet<u16> = requested.difference(&busy).copied().collect();
            let replaced: BTreeSet<u16> = replaced
                .into_iter()
                .filter(|port| !held_by_protected(*port, &remaining, &protected_identities))
                .collect();

            if options.json {
                println!(
                    "{}",
                    json::render(&report_value(&Report {
                        mode: "kill",
                        requested,
                        listeners: &listeners,
                        hints: &hints,
                        skipped: &skipped,
                        stops: &stops,
                        free: &free,
                        busy: &busy,
                        replaced: &replaced,
                        error: None,
                    }))
                );
            } else {
                if !options.quiet && !free.is_empty() {
                    println!("{}", now_free_message(&free));
                }
                for port in &busy {
                    if let Some(listener) = remaining.iter().find(|listener| {
                        listener.holds_port(*port) && has_identity(listener, &protected_identities)
                    }) {
                        eprintln!(
                            "error: port {port} is still in use (held by protected PID {})",
                            listener.pid
                        );
                    } else if replaced.contains(port) {
                        eprintln!(
                            "error: port {port} was claimed by another process after termination \
                             began; it was left running"
                        );
                    } else {
                        eprintln!("error: port {port} is still in use");
                    }
                }
                print_listener_rows(&remaining, true);
                print_stop_errors(&stops);
            }
            1
        }
        WaitState::DiscoveryFailed(error) => {
            let message = format!(
                "could not verify that {} was released: {error}",
                ports_noun(requested)
            );

            if options.json {
                println!(
                    "{}",
                    json::render(&report_value(&Report {
                        mode: "kill",
                        requested,
                        listeners: &listeners,
                        hints: &hints,
                        skipped: &skipped,
                        stops: &stops,
                        free: &BTreeSet::new(),
                        busy: &BTreeSet::new(),
                        replaced: &BTreeSet::new(),
                        error: Some(&message),
                    }))
                );
            } else {
                eprintln!("error: {message}");
                print_stop_errors(&stops);
            }
            1
        }
    }
}

fn print_listener_header(requested: &BTreeSet<u16>, listeners: &[Listener]) {
    let noun = if listeners.len() == 1 {
        "process"
    } else {
        "processes"
    };

    if requested.len() == 1 {
        println!(
            "Found {} {noun} listening on TCP port {}:",
            listeners.len(),
            requested.iter().next().expect("port set is not empty")
        );
    } else {
        println!(
            "Found {} {noun} listening on the requested TCP ports:",
            listeners.len()
        );
    }
}

fn listener_line(listener: &Listener) -> String {
    let addresses = listener
        .addresses
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "  PID {}  {}  ({addresses})",
        listener.pid,
        display_name(listener.name())
    )
}

fn print_listener_rows(listeners: &[Listener], to_stderr: bool) {
    for listener in listeners {
        let line = listener_line(listener);
        if to_stderr {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
    }
}

fn display_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|character| {
            if character.is_control() {
                '?'
            } else {
                character
            }
        })
        .collect();
    const MAX_CHARS: usize = 80;
    if cleaned.chars().count() <= MAX_CHARS {
        cleaned
    } else {
        let mut shortened: String = cleaned.chars().take(MAX_CHARS - 3).collect();
        shortened.push_str("...");
        shortened
    }
}

fn listener_name(listeners: &[Listener], pid: u32) -> &str {
    listeners
        .iter()
        .find(|listener| listener.pid == pid)
        .map(Listener::name)
        .unwrap_or("unknown")
}

fn protected_targets(listeners: &[Listener]) -> Vec<(u32, &'static str)> {
    let mut seen = BTreeSet::new();
    let mut protected = Vec::new();

    for listener in listeners {
        let reason = if listener.pid == process::id() {
            Some("it is the current process")
        } else if platform::is_system_pid(listener.pid) {
            Some("it is a critical system process")
        } else {
            None
        };

        if let Some(reason) = reason {
            if seen.insert(listener.pid) {
                protected.push((listener.pid, reason));
            }
        }
    }

    protected
}

/// Whether a freshly discovered listener still belongs to the process that was
/// originally selected, based on the PID *and* the kernel start time.
fn has_identity(listener: &Listener, identities: &BTreeMap<u32, Option<u64>>) -> bool {
    match identities.get(&listener.pid) {
        Some(Some(expected)) => listener.start_time == Some(*expected),
        Some(None) => true,
        None => false,
    }
}

fn held_by_protected(
    port: u16,
    listeners: &[Listener],
    protected: &BTreeMap<u32, Option<u64>>,
) -> bool {
    listeners
        .iter()
        .any(|listener| listener.holds_port(port) && has_identity(listener, protected))
}

fn held_ports(listeners: &[Listener]) -> BTreeSet<u16> {
    listeners.iter().flat_map(Listener::ports).collect()
}

fn collect_hints(listeners: &[Listener], free: &BTreeSet<u16>) -> Vec<String> {
    let mut hints = Vec::new();
    let mut seen = BTreeSet::new();

    for listener in listeners {
        for hint in platform::hints(listener) {
            if seen.insert(hint.clone()) {
                hints.push(hint);
            }
        }
    }

    if !free.is_empty() {
        for (start, end) in platform::excluded_tcp_ranges() {
            let affected: BTreeSet<u16> = free.range(start..=end).copied().collect();
            if affected.is_empty() {
                continue;
            }

            let hint = excluded_hint(&affected, start, end);
            if seen.insert(hint.clone()) {
                hints.push(hint);
            }
        }
    }

    hints
}

fn excluded_hint(ports: &BTreeSet<u16>, start: u16, end: u16) -> String {
    let range = if start == end {
        start.to_string()
    } else {
        format!("{start}-{end}")
    };
    let (subject, verb) = if ports.len() == 1 {
        (
            format!(
                "TCP port {}",
                ports.iter().next().expect("port set is not empty")
            ),
            "is",
        )
    } else {
        (format!("TCP ports {}", format_ports(ports)), "are")
    };

    format!(
        "{subject} {verb} not held by any process, but Windows has excluded the port range \
         {range}; binding usually fails with \"access denied\" until the reservation is \
         removed (often Hyper-V or WSL). Inspect with \
         `netsh int ipv4 show excludedportrange protocol=tcp` (or ipv6)"
    )
}

fn print_hints(hints: &[String]) {
    for hint in hints {
        println!("hint: {hint}");
    }
}

fn format_ports(ports: &BTreeSet<u16>) -> String {
    ports
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn ports_noun(ports: &BTreeSet<u16>) -> String {
    if ports.len() == 1 {
        format!(
            "TCP port {}",
            ports.iter().next().expect("port set is not empty")
        )
    } else {
        format!("TCP ports {}", format_ports(ports))
    }
}

fn already_free_message(ports: &BTreeSet<u16>) -> String {
    if ports.len() == 1 {
        format!(
            "Port {} is already free.",
            ports.iter().next().expect("port set is not empty")
        )
    } else {
        format!("Ports {} are already free.", format_ports(ports))
    }
}

fn now_free_message(ports: &BTreeSet<u16>) -> String {
    if ports.len() == 1 {
        format!(
            "Port {} is now free.",
            ports.iter().next().expect("port set is not empty")
        )
    } else {
        format!("Ports {} are now free.", format_ports(ports))
    }
}

#[derive(Debug)]
struct StopResult {
    pid: u32,
    name: String,
    outcome: StopOutcome,
    forced: bool,
}

#[derive(Debug)]
struct SkippedTarget {
    pid: u32,
    name: String,
    reason: &'static str,
}

#[derive(Debug)]
enum StopOutcome {
    Stopped,
    AlreadyExited,
    IdentityChanged,
    Failed(io::Error),
}

impl StopOutcome {
    fn label(&self) -> &'static str {
        match self {
            Self::Stopped => "ok",
            Self::AlreadyExited => "process already exited",
            Self::IdentityChanged => "PID was reused; skipped",
            Self::Failed(_) => "failed",
        }
    }

    fn as_str(&self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::AlreadyExited => "already_exited",
            Self::IdentityChanged => "pid_reused",
            Self::Failed(_) => "failed",
        }
    }

    fn error(&self) -> Option<&io::Error> {
        match self {
            Self::Failed(error) => Some(error),
            _ => None,
        }
    }
}

fn classify(result: Result<(), platform::TerminationError>) -> StopOutcome {
    match result {
        Ok(()) => StopOutcome::Stopped,
        Err(platform::TerminationError::NotFound) => StopOutcome::AlreadyExited,
        Err(platform::TerminationError::IdentityChanged) => StopOutcome::IdentityChanged,
        Err(platform::TerminationError::Failed(error)) => StopOutcome::Failed(error),
    }
}

fn print_stop_errors(stops: &[StopResult]) {
    let mut errors: BTreeMap<u32, &io::Error> = BTreeMap::new();
    for stop in stops {
        if let Some(error) = stop.outcome.error() {
            errors.insert(stop.pid, error);
        }
    }
    if errors.is_empty() {
        return;
    }

    eprintln!();
    eprintln!("Termination errors:");
    for (pid, error) in &errors {
        eprintln!("  PID {pid}: {error}");
    }
    if errors
        .values()
        .any(|error| error.kind() == io::ErrorKind::PermissionDenied)
    {
        eprintln!("hint: run with elevated privileges to stop processes owned by other users.");
    }
}

#[derive(Debug)]
enum WaitState {
    Released,
    Listening {
        listeners: Vec<Listener>,
        replaced: BTreeSet<u16>,
    },
    DiscoveryFailed(io::Error),
}

fn wait_for_release(
    ports: &BTreeSet<u16>,
    targets: &BTreeSet<u32>,
    deadline: Instant,
) -> WaitState {
    loop {
        let result = platform::listeners(ports);
        let now = Instant::now();

        match result {
            Ok(listeners) if listeners.is_empty() => return WaitState::Released,
            Ok(listeners) => {
                let held = held_ports(&listeners);
                let replaced: BTreeSet<u16> = held
                    .iter()
                    .copied()
                    .filter(|port| {
                        !listeners.iter().any(|listener| {
                            listener.holds_port(*port) && targets.contains(&listener.pid)
                        })
                    })
                    .collect();

                if replaced.len() == held.len() || now >= deadline {
                    return WaitState::Listening {
                        listeners,
                        replaced,
                    };
                }
            }
            Err(error) => {
                if now >= deadline {
                    return WaitState::DiscoveryFailed(error);
                }
            }
        }

        let remaining = deadline.saturating_duration_since(Instant::now());
        if !remaining.is_zero() {
            thread::sleep(remaining.min(POLL_INTERVAL));
        }
    }
}

struct Report<'a> {
    mode: &'static str,
    requested: &'a BTreeSet<u16>,
    listeners: &'a [Listener],
    hints: &'a [String],
    skipped: &'a [SkippedTarget],
    stops: &'a [StopResult],
    free: &'a BTreeSet<u16>,
    busy: &'a BTreeSet<u16>,
    replaced: &'a BTreeSet<u16>,
    error: Option<&'a str>,
}

fn report_value(report: &Report<'_>) -> Value {
    Value::Object(vec![
        ("schema_version", Value::Number(1)),
        ("mode", Value::String(report.mode.to_string())),
        ("requested_ports", ports_value(report.requested)),
        ("listeners", listeners_value(report.listeners)),
        ("hints", hints_value(report.hints)),
        ("skipped", skipped_value(report.skipped)),
        ("stops", stops_value(report.stops)),
        ("free_ports", ports_value(report.free)),
        ("busy_ports", ports_value(report.busy)),
        ("replaced_ports", ports_value(report.replaced)),
        (
            "error",
            match report.error {
                Some(error) => Value::String(error.to_string()),
                None => Value::Null,
            },
        ),
    ])
}

fn list_report(listeners: &[Listener], error: Option<&str>) -> Value {
    Value::Object(vec![
        ("schema_version", Value::Number(1)),
        ("mode", Value::String("list".to_string())),
        ("listeners", listeners_value(listeners)),
        (
            "error",
            match error {
                Some(error) => Value::String(error.to_string()),
                None => Value::Null,
            },
        ),
    ])
}

fn ports_value(ports: &BTreeSet<u16>) -> Value {
    Value::Array(
        ports
            .iter()
            .map(|port| Value::Number(u64::from(*port)))
            .collect(),
    )
}

fn listeners_value(listeners: &[Listener]) -> Value {
    Value::Array(
        listeners
            .iter()
            .map(|listener| {
                Value::Object(vec![
                    ("pid", Value::Number(u64::from(listener.pid))),
                    ("process", Value::String(listener.name().to_string())),
                    (
                        "addresses",
                        Value::Array(
                            listener
                                .addresses
                                .iter()
                                .map(|address| Value::String(address.to_string()))
                                .collect(),
                        ),
                    ),
                ])
            })
            .collect(),
    )
}

fn stops_value(stops: &[StopResult]) -> Value {
    Value::Array(
        stops
            .iter()
            .map(|stop| {
                Value::Object(vec![
                    ("pid", Value::Number(u64::from(stop.pid))),
                    ("process", Value::String(stop.name.clone())),
                    ("result", Value::String(stop.outcome.as_str().to_string())),
                    ("forced", Value::Bool(stop.forced)),
                    (
                        "error",
                        match stop.outcome.error() {
                            Some(error) => Value::String(error.to_string()),
                            None => Value::Null,
                        },
                    ),
                ])
            })
            .collect(),
    )
}

fn skipped_value(skipped: &[SkippedTarget]) -> Value {
    Value::Array(
        skipped
            .iter()
            .map(|target| {
                Value::Object(vec![
                    ("pid", Value::Number(u64::from(target.pid))),
                    ("process", Value::String(target.name.clone())),
                    ("reason", Value::String(target.reason.to_string())),
                ])
            })
            .collect(),
    )
}

fn hints_value(hints: &[String]) -> Value {
    Value::Array(
        hints
            .iter()
            .map(|hint| Value::String(hint.clone()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    fn listener(pid: u32, name: Option<&str>, address: &str) -> Listener {
        Listener {
            pid,
            process_name: name.map(str::to_string),
            start_time: None,
            addresses: vec![address.parse::<SocketAddr>().unwrap()],
        }
    }

    fn ports(values: &[u16]) -> BTreeSet<u16> {
        values.iter().copied().collect()
    }

    #[test]
    fn sanitizes_process_names() {
        assert_eq!(display_name("node"), "node");
        assert_eq!(display_name("a\nb\u{1b}[31m"), "a?b?[31m");
        let long_name = "x".repeat(100);
        let shortened = display_name(&long_name);
        assert_eq!(shortened.chars().count(), 80);
        assert!(shortened.ends_with("..."));
    }

    #[test]
    fn protects_the_current_process() {
        let current = listener(process::id(), Some("killport"), "127.0.0.1:3000");
        assert_eq!(
            protected_targets(&[current]),
            vec![(process::id(), "it is the current process")]
        );
    }

    #[test]
    fn deduplicates_protected_targets() {
        let system_pid = if platform::is_system_pid(1) { 1 } else { 4 };
        let listeners = vec![
            listener(system_pid, Some("system"), "127.0.0.1:3000"),
            listener(system_pid, Some("system"), "[::1]:3000"),
        ];
        assert_eq!(protected_targets(&listeners).len(), 1);
    }

    #[test]
    fn matches_identity_by_pid_and_start_time() {
        let mut process = listener(7, Some("node"), "127.0.0.1:3000");
        process.start_time = Some(100);

        let mut identities = BTreeMap::new();
        identities.insert(7, Some(100));
        assert!(has_identity(&process, &identities));

        identities.insert(7, Some(200));
        assert!(!has_identity(&process, &identities));

        identities.insert(7, None);
        assert!(has_identity(&process, &identities));

        assert!(!has_identity(&process, &BTreeMap::new()));
    }

    #[test]
    fn finds_names_by_pid() {
        let listeners = vec![
            listener(7, Some("node"), "127.0.0.1:3000"),
            listener(8, None, "[::1]:3000"),
        ];
        assert_eq!(listener_name(&listeners, 7), "node");
        assert_eq!(listener_name(&listeners, 8), "unknown");
    }

    #[test]
    fn collects_ports_from_every_address() {
        let listener = Listener {
            pid: 7,
            process_name: Some("node".to_string()),
            start_time: None,
            addresses: vec![
                "127.0.0.1:3000".parse().unwrap(),
                "[::1]:3000".parse().unwrap(),
                "127.0.0.1:5173".parse().unwrap(),
            ],
        };
        assert_eq!(held_ports(&[listener]), ports(&[3000, 5173]));
    }

    #[test]
    fn formats_port_messages() {
        assert_eq!(format_ports(&ports(&[3000, 8080])), "3000, 8080");
        assert_eq!(
            already_free_message(&ports(&[3000])),
            "Port 3000 is already free."
        );
        assert_eq!(
            already_free_message(&ports(&[3000, 8080])),
            "Ports 3000, 8080 are already free."
        );
        assert_eq!(now_free_message(&ports(&[3000])), "Port 3000 is now free.");
        assert_eq!(
            now_free_message(&ports(&[3000, 8080])),
            "Ports 3000, 8080 are now free."
        );
        assert_eq!(ports_noun(&ports(&[3000])), "TCP port 3000");
        assert_eq!(ports_noun(&ports(&[3000, 8080])), "TCP ports 3000, 8080");
    }

    #[test]
    fn formats_excluded_range_hints() {
        let hint = excluded_hint(&ports(&[5000, 5001]), 5000, 5009);
        assert!(hint.contains("TCP ports 5000, 5001 are not held"), "{hint}");
        assert!(hint.contains("range 5000-5009"), "{hint}");

        let hint = excluded_hint(&ports(&[5357]), 5357, 5357);
        assert!(hint.contains("TCP port 5357 is not held"), "{hint}");
        assert!(hint.contains("range 5357"), "{hint}");
    }

    #[test]
    fn builds_a_kill_report() {
        let listeners = vec![listener(7, Some("node"), "127.0.0.1:3000")];
        let stops = vec![StopResult {
            pid: 7,
            name: "node".to_string(),
            outcome: StopOutcome::Stopped,
            forced: false,
        }];
        let requested = ports(&[3000]);
        let skipped = vec![SkippedTarget {
            pid: 9,
            name: "system".to_string(),
            reason: "it is a critical system process",
        }];
        let hints = vec!["this port is held by a Windows service".to_string()];
        let value = report_value(&Report {
            mode: "kill",
            requested: &requested,
            listeners: &listeners,
            hints: &hints,
            skipped: &skipped,
            stops: &stops,
            free: &requested,
            busy: &BTreeSet::new(),
            replaced: &BTreeSet::new(),
            error: None,
        });
        let rendered = json::render(&value);
        assert!(rendered.contains("\"schema_version\": 1"));
        assert!(rendered.contains("\"mode\": \"kill\""));
        assert!(rendered.contains("\"pid\": 7"));
        assert!(rendered.contains("\"result\": \"stopped\""));
        assert!(rendered.contains("\"reason\": \"it is a critical system process\""));
        assert!(rendered.contains("\"hints\": ["));
    }
}
