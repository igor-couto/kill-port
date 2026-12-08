# killport

[![CI](https://github.com/igor-couto/kill-port/actions/workflows/ci.yml/badge.svg)](https://github.com/igor-couto/kill-port/actions/workflows/ci.yml)

A small command-line tool that frees one or more TCP ports by finding and
terminating the processes listening on them. It runs on Linux and Windows and
has no runtime dependencies or third-party Rust crates.

## Usage

```text
killport [OPTIONS] <PORT>...
```

```console
$ killport 3000
Found 1 process listening on TCP port 3000:
  PID 12345  node  (127.0.0.1:3000)

Stopping PID 12345 (node)... ok
Port 3000 is now free.
```

Only TCP sockets in the listening state are considered. Ports with no listener
are reported as already free, and a run where every requested port is free
exits successfully, which makes it safe to use in scripts.

### Free several ports

Pass several ports as separate arguments, as a range, or as a comma-separated
list:

```console
$ killport 3000 5173 8080
$ killport 3000-3010
$ killport 3000,5173
```

Duplicate ports are removed, so `killport 3000 3000-3001` is the same as
`killport 3000 3001`.

### Preview what would be killed

```console
$ killport --dry-run 3000
Found 1 process listening on TCP port 3000:
  PID 12345  node  (127.0.0.1:3000)

Dry run: no processes were terminated.
```

### List what is listening

```console
$ killport --list
  PID 12345  node  (127.0.0.1:3000, [::1]:3000)
```

`--list` prints one line per process and never terminates anything. Listing is
best effort: listeners whose owning process cannot be inspected are omitted.

### Machine-readable output

```console
$ killport --json --dry-run 3000
{
  "schema_version": 1,
  "mode": "dry_run",
  "requested_ports": [
    3000
  ],
  "listeners": [
    {
      "pid": 12345,
      "process": "node",
      "addresses": [
        "127.0.0.1:3000"
      ]
    }
  ],
  "hints": [],
  "skipped": [],
  "stops": [],
  "free_ports": [],
  "busy_ports": [
    3000
  ],
  "replaced_ports": [],
  "error": null
}
```

`--json` works for kill, dry-run, and list mode and always prints exactly one
JSON document.

### Quiet mode

```console
$ killport --quiet 3000
```

Nothing is printed on success; errors still go to standard error. `--quiet`
cannot be combined with `--json` or `--list`. `--list` also rejects port
arguments, `--dry-run`, `--timeout`, and `--skip-protected`, because it never
terminates anything.

### Other options

```text
-n, --dry-run         List matching processes without terminating them
    --json            Print machine-readable JSON instead of the text output
    --list            List every process listening on a TCP port and exit
-q, --quiet           Print nothing on success; errors still go to standard error
    --skip-protected  Skip protected processes and terminate the others
    --timeout <SECS>  Seconds to wait for the port to close before forcing an exit
                      (0-3600) [default: 5]
-h, --help            Print help
-V, --version         Print version
```

## Behavior

- Finds every process that owns a listening TCP socket on any requested port,
  including IPv4 and IPv6 listeners and processes that listen on several of the
  requested ports at once.
- On Linux, reads `/proc/net/tcp*` and maps socket inodes to processes through
  `/proc/<pid>/fd`. It sends `SIGTERM` first and escalates to `SIGKILL` after
  `--timeout` if the port is still held.
- On Windows, reads the TCP listener table through `GetExtendedTcpTable` and
  calls `TerminateProcess` for each owning process. Termination is immediate.
- If processes share a port (for example with `SO_REUSEPORT`), all of them are
  stopped.
- The current process, PID 1 on Linux, and Windows system processes (PID 0-4)
  are never terminated. By default a protected listener makes the command
  refuse to run; `--skip-protected` leaves those processes alone and terminates
  the others. If a process binds a requested port during shutdown, it is left
  alone and the command reports failure for that port.
- Before signalling a process, `killport` re-checks its kernel start time, so a
  PID that was reused between discovery and termination is never killed.

## Diagnostics

`killport` prints an advisory `hint:` when a port is stuck for a reason that a
process list does not explain:

- **Windows excluded port ranges.** A port inside a range reserved by Hyper-V,
  WSL, or another component has no listener but usually cannot be bound; bind
  returns "access denied". The hint names the range and the `netsh` command that
  shows it.
- **Forwarded ports.** Listeners owned by `wslrelay.exe`, `wslhost.exe`, or
  Docker's forwarding processes get a hint to stop the workload (or run
  `killport` inside the WSL distribution) instead of killing the forwarder.
  `svchost.exe` listeners are identified as Windows services.
- **systemd and containers (Linux).** A listener in a systemd unit's cgroup gets
  the matching `systemctl stop` command; PID 1 (socket activation) and container
  proxy processes get container/systemd hints.

Hints are advisory: they appear on standard output as `hint:` lines and in the
`hints` array of kill and dry-run `--json` output, and they never change the
exit code.
- Linux hides file descriptors of other users' processes unless you have
  elevated privileges. If a requested port is in use but the owner cannot be
  inspected, the command fails rather than claiming the port is free. `--list`
  is best effort instead and omits what it cannot see.

## Install

### Quick install (Linux)

```console
$ curl -fsSL https://igor-couto.github.io/kill-port/install.sh | sh
```

The script resolves the latest release, downloads the static archive for your
architecture, verifies `SHA256SUMS` against the killport release key, and
installs the binary, man page, and shell completions under `~/.local` (or
`/usr/local` when run as root). Pass `--version X.Y.Z` and `--prefix DIR` to
override, or `--dry-run` to download and verify without installing:

```console
$ curl -fsSL https://igor-couto.github.io/kill-port/install.sh | sh -s -- --version 0.2.0
$ curl -fsSL https://igor-couto.github.io/kill-port/install.sh | sh -s -- --dry-run
```

`gpg` is required because verification is mandatory. macOS is not supported.
The script also lives in [`scripts/install.sh`](scripts/install.sh) if you want
to read it before running.

With the default `~/.local` prefix, man-db does not search that tree by default,
so read the installed page with:

```console
$ MANPATH="$HOME/.local/share/man:$MANPATH" man killport
```

Installing with `--prefix /usr/local` (for example via `sudo`) makes
`man killport` work without `MANPATH` changes.

### Prebuilt binaries

[Releases](https://github.com/igor-couto/kill-port/releases) ship ready-to-run
builds, so a Rust toolchain is not required:

| Platform | File |
| --- | --- |
| Linux x86_64 | `killport-<version>-linux-x86_64.tar.gz` |
| Linux aarch64 | `killport-<version>-linux-aarch64.tar.gz` |
| Linux armv7 | `killport-<version>-linux-armv7.tar.gz` |
| Linux riscv64 | `killport-<version>-linux-riscv64.tar.gz` |
| Windows x86_64 | `killport-<version>-windows-x86_64.zip` |
| Windows aarch64 | `killport-<version>-windows-aarch64.zip` |

Linux builds are statically linked against musl, so the same archive runs on any
distribution regardless of its glibc version.

On Linux, extract the archive and install the binary:

```console
$ tar -xzf killport-0.2.0-linux-x86_64.tar.gz
$ sudo install -m 0755 killport /usr/local/bin/killport
```

On Windows, extract the ZIP and copy `killport.exe` to a directory on your
`PATH`.

### Man page and shell completions

Linux archives also contain the `killport.1` man page and completion scripts for
bash, zsh, fish, and PowerShell. The `.deb` and `.rpm` packages install them
under `/usr/share`, so `man killport` and tab completion work right after
installation.

For an archive install, copy them to the matching directories:

```console
$ sudo install -m 0644 killport.1 /usr/local/share/man/man1/
$ man killport

$ install -D -m 0644 completions/killport.bash ~/.local/share/bash-completion/completions/killport
$ install -D -m 0644 completions/_killport ~/.zsh/completions/_killport
$ install -D -m 0644 completions/killport.fish ~/.config/fish/completions/killport.fish
```

Zsh only reads `~/.zsh/completions` if that directory is on `$fpath`, so add
`fpath=(~/.zsh/completions $fpath)` before `compinit` in `~/.zshrc`. On Windows,
dot-source `completions\killport.ps1` from your PowerShell profile:

```powershell
. "$HOME\Documents\PowerShell\completions\killport.ps1"
```

### Chocolatey (Windows)

If you use [Chocolatey](https://chocolatey.org/), install from an elevated
shell:

```console
$ choco install killport
```

### WinGet (Windows)

```console
$ winget install IgorCouto.killport
```

### RPM packages

Releases also include RPM packages for x86_64, aarch64, and riscv64:

```console
$ sudo rpm -U killport-0.2.0-1.x86_64.rpm
```

### Debian and Ubuntu packages (single .deb)

Releases also include `.deb` packages for amd64, arm64, and riscv64:

```console
$ sudo apt install ./killport_0.2.0-1_amd64.deb
```

### APT repository (Debian and Ubuntu)

`killport` is also published to a signed APT repository, which keeps the package
up to date through the normal `apt upgrade` flow. Add the repository once:

```console
$ sudo install -d -m 0755 /etc/apt/keyrings
$ curl -fsSL https://igor-couto.github.io/kill-port/killport.gpg | \
    sudo tee /etc/apt/keyrings/killport.gpg > /dev/null
$ echo "deb [signed-by=/etc/apt/keyrings/killport.gpg] https://igor-couto.github.io/kill-port/ stable main" | \
    sudo tee /etc/apt/sources.list.d/killport.list
$ sudo apt update
$ sudo apt install killport
```

### Verifying a download

Releases produced by the release workflow include a `SHA256SUMS` file covering
all archives and packages:

```console
$ sha256sum -c SHA256SUMS
```

When release signing is configured, every asset has a detached ASCII-armored
signature:

```console
$ gpg --verify killport-0.2.0-linux-x86_64.tar.gz.asc killport-0.2.0-linux-x86_64.tar.gz
```

### Build from source

From this directory:

```console
cargo install --path .
```

Or build release binaries:

```console
cargo build --release
```

The executable is written to `target/release/killport` on Linux or
`target\release\killport.exe` on Windows. To use it without specifying the
build path, copy it to a directory on your `PATH`; for example, on Windows:

```powershell
$installDir = "$env:LOCALAPPDATA\Programs\killport"
New-Item -ItemType Directory -Force $installDir | Out-Null
Copy-Item target\release\killport.exe $installDir
# Add $installDir to the user PATH, then open a new terminal.
```

Killing processes owned by another user requires `sudo` on Linux or an
elevated terminal on Windows.

The Chocolatey, WinGet, and APT listings are populated by the release
automation. If a release is not listed in a registry yet, use the release
archives above; see [docs/publishing.md](docs/publishing.md) for how the
publishing pipeline works.

## Exit codes

| Code | Meaning |
| ---: | --- |
| `0` | Every requested port is free, a dry run completed, or `--list` completed |
| `1` | Discovery failed or a requested port could not be freed |
| `2` | Invalid command-line usage |

## Development

```console
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

The integration test spawns a helper process that owns a real TCP listener,
then runs the CLI against it. The test suite therefore runs on both supported
operating systems without any external tools. GitHub Actions runs the same
checks on Ubuntu and Windows.

The command-line surface lives in [src/cli/spec.rs](src/cli/spec.rs): the flag
table there drives both parsing and `--help`. The test suite also checks
[docs/killport.1](docs/killport.1) and every script under `completions/` against
that table, so adding or removing a flag means updating the man page and the
four completion scripts as well; `cargo test` reports exactly what is out of
date. CI additionally renders the man page with `groff` and parses each
completion script.

## Releasing

Pushing a tag whose name matches the current `Cargo.toml` version (`v0.2.0`
for `0.2.0`) runs the release workflow. It builds every target, creates the
GitHub Release with the archives, RPM/DEB packages, `SHA256SUMS` and GPG
signatures, and then publishes the version to Chocolatey, WinGet, and the APT
repository. Publishing is idempotent and can be re-run or backfilled from the
Actions tab; see [docs/publishing.md](docs/publishing.md).

## License

Released under the [MIT License](LICENSE). You are free to use, modify, and
redistribute this software, including commercially, provided the copyright
notice and license text are retained.

### Author

* **Igor Couto** - [igor.fcouto@gmail.com](mailto:igor.fcouto@gmail.com)