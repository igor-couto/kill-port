use std::env;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(10);

#[test]
#[ignore = "helper process spawned by cli_integration_tests"]
fn port_holder_process() {
    let Ok(ports) = env::var("KILL_PORT_TEST_HOLDER_PORTS") else {
        return;
    };

    let mut listeners = Vec::new();
    for port in ports.split(',') {
        let port: u16 = port.parse().expect("valid test port");
        listeners.push(TcpListener::bind(("127.0.0.1", port)).expect("bind test listener"));
    }

    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

#[test]
fn frees_a_listening_tcp_port() {
    let port = reserve_port();
    let mut holder = ChildGuard::spawn(&[port]);

    wait_until_listening(port).unwrap_or_else(|error| {
        panic!(
            "helper process {} did not listen on port {port}: {error}",
            holder.0.id()
        )
    });

    let dry_run = run_cli(&["--dry-run", &port.to_string()]);
    assert!(
        dry_run.status.success(),
        "dry run failed: {}",
        String::from_utf8_lossy(&dry_run.stderr)
    );
    let dry_run_stdout = String::from_utf8_lossy(&dry_run.stdout);
    assert!(dry_run_stdout.contains(&format!("PID {}", holder.0.id())));
    assert!(dry_run_stdout.contains("Dry run"));
    assert!(
        holder.0.try_wait().unwrap().is_none(),
        "dry run must not terminate the listener"
    );

    let output = run_cli(&[&port.to_string()]);
    assert!(
        output.status.success(),
        "kill failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains(&format!("Port {port} is now free.")),
        "unexpected output: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        wait_for_exit(&mut holder.0, WAIT),
        "listener process was not terminated"
    );
}

#[test]
fn frees_multiple_ports_in_one_run() {
    let reserved = reserve_ports(2);
    let mut holder = ChildGuard::spawn(&reserved);

    for port in &reserved {
        wait_until_listening(*port)
            .unwrap_or_else(|error| panic!("helper did not listen on port {port}: {error}"));
    }

    let arguments: Vec<String> = reserved.iter().map(ToString::to_string).collect();
    let output = run_cli(&[&arguments[0], &arguments[1]]);
    assert!(
        output.status.success(),
        "kill failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let mut ordered = reserved.clone();
    ordered.sort_unstable();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(&format!(
            "Ports {}, {} are now free.",
            ordered[0], ordered[1]
        )),
        "unexpected output: {stdout}"
    );
    assert!(
        wait_for_exit(&mut holder.0, WAIT),
        "listener process was not terminated"
    );
}

#[test]
fn reports_a_port_that_is_already_free() {
    let reserved = reserve_ports(2);
    let busy = reserved[0];
    let free = reserved[1];
    let mut holder = ChildGuard::spawn(&[busy]);
    wait_until_listening(busy).unwrap_or_else(|error| panic!("helper did not listen: {error}"));

    let output = run_cli(&[&busy.to_string(), &free.to_string()]);
    assert!(
        output.status.success(),
        "kill failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(&format!("Port {free} is already free.")),
        "unexpected output: {stdout}"
    );
    assert!(
        stdout.contains("are now free."),
        "unexpected output: {stdout}"
    );
    assert!(wait_for_exit(&mut holder.0, WAIT));
}

#[test]
fn reports_an_unused_port_as_free() {
    let port = reserve_port();
    let output = run_cli(&[&port.to_string()]);
    assert!(
        output.status.success(),
        "unexpected failure: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("already free"));
}

#[test]
fn dry_run_json_describes_listeners() {
    let port = reserve_port();
    let mut holder = ChildGuard::spawn(&[port]);
    wait_until_listening(port).unwrap_or_else(|error| panic!("helper did not listen: {error}"));

    let output = run_cli(&["--json", "--dry-run", &port.to_string()]);
    assert!(
        output.status.success(),
        "dry run failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("\"mode\": \"dry_run\""), "{stdout}");
    assert!(stdout.contains("\"skipped\": []"), "{stdout}");
    assert!(
        stdout.contains(&format!("\"pid\": {}", holder.0.id())),
        "{stdout}"
    );
    assert!(
        holder.0.try_wait().unwrap().is_none(),
        "dry run must not terminate the listener"
    );
}

#[test]
fn quiet_kills_without_output() {
    let port = reserve_port();
    let mut holder = ChildGuard::spawn(&[port]);
    wait_until_listening(port).unwrap_or_else(|error| panic!("helper did not listen: {error}"));

    let output = run_cli(&["--quiet", &port.to_string()]);
    assert!(
        output.status.success(),
        "kill failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stdout.is_empty(),
        "quiet mode printed: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(wait_for_exit(&mut holder.0, WAIT));
}

#[test]
fn skip_protected_still_terminates_normal_targets() {
    let port = reserve_port();
    let mut holder = ChildGuard::spawn(&[port]);
    wait_until_listening(port).unwrap_or_else(|error| panic!("helper did not listen: {error}"));

    let output = run_cli(&["--skip-protected", &port.to_string()]);
    assert!(
        output.status.success(),
        "kill failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(wait_for_exit(&mut holder.0, WAIT));
}

#[test]
fn lists_listeners_as_json() {
    let output = run_cli(&["--list", "--json"]);
    assert!(
        output.status.success(),
        "list failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.trim_start().starts_with('{'), "{stdout}");
    assert!(stdout.contains("\"mode\": \"list\""), "{stdout}");
    assert!(stdout.contains("\"listeners\""), "{stdout}");
}

#[test]
fn lists_a_known_listener() {
    let port = reserve_port();
    let holder = ChildGuard::spawn(&[port]);
    wait_until_listening(port).unwrap_or_else(|error| panic!("helper did not listen: {error}"));

    let output = run_cli(&["--list"]);
    assert!(
        output.status.success(),
        "list failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(&format!("PID {}", holder.0.id())),
        "unexpected output: {stdout}"
    );
    assert!(stdout.contains(&format!(":{port}")), "{stdout}");
}

#[test]
fn rejects_invalid_usage_with_exit_code_two() {
    for args in [
        &["not-a-port"][..],
        &["0"][..],
        &[][..],
        &["--list", "3000"][..],
        &["--list", "--dry-run"][..],
        &["--list", "--timeout", "5"][..],
        &["--list", "--quiet"][..],
        &["--list", "--skip-protected"][..],
        &["--quiet", "--json", "3000"][..],
        &["3005-3000"][..],
    ] {
        let output = run_cli(args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "args {args:?}: stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stderr).contains("error:"));
    }
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_killport"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run killport")
}

fn reserve_port() -> u16 {
    reserve_ports(1)[0]
}

fn reserve_ports(count: usize) -> Vec<u16> {
    let listeners: Vec<TcpListener> = (0..count)
        .map(|_| TcpListener::bind(("127.0.0.1", 0)).expect("reserve a local port"))
        .collect();
    listeners
        .iter()
        .map(|listener| listener.local_addr().expect("local address").port())
        .collect()
}

fn wait_until_listening(port: u16) -> Result<(), String> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err("timed out waiting for the listener".to_string())
}

fn wait_for_exit(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Err(_) => return false,
        }
    }
    false
}

struct ChildGuard(Child);

impl ChildGuard {
    fn spawn(ports: &[u16]) -> Self {
        let executable = env::current_exe().expect("integration test executable");
        let ports = ports
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let child = Command::new(executable)
            .args(["--ignored", "--exact", "port_holder_process"])
            .env("KILL_PORT_TEST_HOLDER_PORTS", ports)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn port holder");
        Self(child)
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
