mod spec;

use spec::{FlagId, DEFAULT_TIMEOUT_SECS, FLAGS, MAX_TIMEOUT_SECS};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub ports: BTreeSet<u16>,
    pub dry_run: bool,
    pub timeout: Duration,
    pub json: bool,
    pub quiet: bool,
    pub list: bool,
    pub skip_protected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Run(Options),
}

pub fn help() -> String {
    spec::render_help()
}

pub fn version() -> String {
    format!("{} {}", spec::NAME, env!("CARGO_PKG_VERSION"))
}

pub fn parse<I>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    let mut ports = BTreeSet::new();
    let mut dry_run = false;
    let mut timeout = Duration::from_secs(DEFAULT_TIMEOUT_SECS);
    let mut timeout_given = false;
    let mut json = false;
    let mut quiet = false;
    let mut list = false;
    let mut skip_protected = false;
    let mut positional_only = false;

    while let Some(raw_arg) = args.next() {
        let arg = raw_arg
            .into_string()
            .map_err(|_| "arguments must be valid UTF-8".to_string())?;

        if !positional_only {
            if arg == "--" {
                positional_only = true;
                continue;
            }

            let parsed_flag = if let Some(long_arg) = arg.strip_prefix("--") {
                let (long, inline) = match long_arg.split_once('=') {
                    Some((long, value)) => (long, Some(value)),
                    None => (long_arg, None),
                };
                let flag = FLAGS
                    .iter()
                    .find(|flag| flag.long == long)
                    .ok_or_else(|| format!("unknown option '{arg}'"))?;
                Some((flag, inline))
            } else if arg.starts_with('-') && arg != "-" {
                let tail = arg.strip_prefix('-').expect("argument starts with '-'");
                let mut chars = tail.chars();
                let Some(short) = chars.next() else {
                    return Err(format!("unknown option '{arg}'"));
                };
                if chars.next().is_some() {
                    return Err(format!("unknown option '{arg}'"));
                }
                let flag = FLAGS
                    .iter()
                    .find(|flag| flag.short == Some(short))
                    .ok_or_else(|| format!("unknown option '{arg}'"))?;
                Some((flag, None))
            } else {
                None
            };

            if let Some((flag, inline)) = parsed_flag {
                let value = if flag.value.is_some() {
                    Some(match inline {
                        Some(value) => value.to_string(),
                        None => args
                            .next()
                            .ok_or_else(|| format!("option '--{}' requires a value", flag.long))?
                            .into_string()
                            .map_err(|_| "arguments must be valid UTF-8".to_string())?,
                    })
                } else {
                    if inline.is_some() {
                        return Err(format!("option '--{}' does not take a value", flag.long));
                    }
                    None
                };

                match flag.id {
                    FlagId::DryRun => dry_run = true,
                    FlagId::Json => json = true,
                    FlagId::List => list = true,
                    FlagId::Quiet => quiet = true,
                    FlagId::SkipProtected => skip_protected = true,
                    FlagId::Timeout => {
                        let value = value
                            .ok_or_else(|| "option '--timeout' requires a value".to_string())?;
                        timeout = parse_timeout(&value)?;
                        timeout_given = true;
                    }
                    FlagId::Help => return Ok(Command::Help),
                    FlagId::Version => return Ok(Command::Version),
                }
                continue;
            }
        }

        parse_port_spec(&arg, &mut ports)?;
    }

    if quiet && json {
        return Err("option '--quiet' cannot be used with '--json'".to_string());
    }

    if list {
        if !ports.is_empty() {
            return Err("option '--list' does not accept port arguments".to_string());
        }
        if dry_run {
            return Err("option '--list' cannot be used with '--dry-run'".to_string());
        }
        if timeout_given {
            return Err("option '--list' cannot be used with '--timeout'".to_string());
        }
        if quiet {
            return Err("option '--quiet' cannot be used with '--list'".to_string());
        }
        if skip_protected {
            return Err("option '--skip-protected' cannot be used with '--list'".to_string());
        }
    } else if ports.is_empty() {
        return Err("missing required argument '<PORT>'".to_string());
    }

    Ok(Command::Run(Options {
        ports,
        dry_run,
        timeout,
        json,
        quiet,
        list,
        skip_protected,
    }))
}

/// Parses one positional argument: `3000`, `3000-3010`, or `3000,8080`.
fn parse_port_spec(value: &str, ports: &mut BTreeSet<u16>) -> Result<(), String> {
    if value == "-" {
        return Err("invalid port '-': expected a number from 1 to 65535".to_string());
    }

    for piece in value.split(',') {
        match piece.split_once('-') {
            Some((start, end)) => {
                let start = parse_port(start)?;
                let end = parse_port(end)?;
                if start > end {
                    return Err(format!(
                        "invalid port range '{piece}': start must not be greater than end"
                    ));
                }
                ports.extend(start..=end);
            }
            None => {
                ports.insert(parse_port(piece)?);
            }
        }
    }

    Ok(())
}

fn parse_port(value: &str) -> Result<u16, String> {
    let port = value
        .parse::<u16>()
        .map_err(|_| format!("invalid port '{value}': expected a number from 1 to 65535"))?;
    if port == 0 {
        return Err("invalid port '0': expected a number from 1 to 65535".to_string());
    }
    Ok(port)
}

fn parse_timeout(value: &str) -> Result<Duration, String> {
    let seconds = value
        .parse::<u64>()
        .map_err(|_| format!("invalid timeout '{value}': expected a whole number of seconds"))?;
    if seconds > MAX_TIMEOUT_SECS {
        return Err(format!(
            "invalid timeout '{value}': expected a value from 0 to {MAX_TIMEOUT_SECS} seconds"
        ));
    }
    Ok(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(OsString::from))
    }

    fn run_options(args: &[&str]) -> Options {
        match parse_args(args) {
            Ok(Command::Run(options)) => options,
            other => panic!("expected run command, got {other:?}"),
        }
    }

    fn ports(values: &[u16]) -> BTreeSet<u16> {
        values.iter().copied().collect()
    }

    #[test]
    fn parses_port_with_defaults() {
        assert_eq!(
            run_options(&["3000"]),
            Options {
                ports: ports(&[3000]),
                dry_run: false,
                timeout: Duration::from_secs(5),
                json: false,
                quiet: false,
                list: false,
                skip_protected: false,
            }
        );
    }

    #[test]
    fn parses_options_in_any_order() {
        let options = run_options(&["--timeout", "12", "-n", "8080"]);
        assert_eq!(options.ports, ports(&[8080]));
        assert!(options.dry_run);
        assert_eq!(options.timeout, Duration::from_secs(12));

        let options = run_options(&["9000", "--dry-run", "--timeout=0"]);
        assert_eq!(options.ports, ports(&[9000]));
        assert!(options.dry_run);
        assert_eq!(options.timeout, Duration::ZERO);
    }

    #[test]
    fn parses_multiple_ports_ranges_and_lists() {
        let options = run_options(&["3000", "5173", "8080"]);
        assert_eq!(options.ports, ports(&[3000, 5173, 8080]));

        let options = run_options(&["3000-3002"]);
        assert_eq!(options.ports, ports(&[3000, 3001, 3002]));

        let options = run_options(&["3000,5173", "8080-8081"]);
        assert_eq!(options.ports, ports(&[3000, 5173, 8080, 8081]));

        let options = run_options(&["3000-3001,8080"]);
        assert_eq!(options.ports, ports(&[3000, 3001, 8080]));
    }

    #[test]
    fn deduplicates_ports() {
        let options = run_options(&["3000", "3000", "3000-3001", "3001"]);
        assert_eq!(options.ports, ports(&[3000, 3001]));
    }

    #[test]
    fn supports_option_terminator() {
        assert_eq!(run_options(&["--", "3000"]).ports, ports(&[3000]));
    }

    #[test]
    fn rejects_invalid_ports() {
        for args in [
            &[] as &[&str],
            &["0"],
            &["65536"],
            &["abc"],
            &["-1"],
            &["3000-0"],
            &["3005-3000"],
            &["3000-"],
            &["3000,"],
            &["3000 4000"],
        ] {
            assert!(parse_args(args).is_err(), "args should fail: {args:?}");
        }
    }

    #[test]
    fn rejects_invalid_options() {
        assert!(parse_args(&["--wat", "3000"]).is_err());
        assert!(parse_args(&["--timeout"]).is_err());
        assert!(parse_args(&["--timeout", "nope", "3000"]).is_err());
        assert!(parse_args(&["--timeout", "3601", "3000"]).is_err());
        assert!(parse_args(&["-x", "3000"]).is_err());
        assert!(parse_args(&["-nV", "3000"]).is_err());
        assert!(parse_args(&["--dry-run=1", "3000"]).is_err());
    }

    #[test]
    fn rejects_conflicting_modes() {
        assert!(parse_args(&["--list", "3000"]).is_err());
        assert!(parse_args(&["--list", "--dry-run"]).is_err());
        assert!(parse_args(&["--list", "--timeout", "5"]).is_err());
        assert!(parse_args(&["--list", "--quiet"]).is_err());
        assert!(parse_args(&["--list", "--skip-protected"]).is_err());
        assert!(parse_args(&["--quiet", "--json", "3000"]).is_err());
    }

    #[test]
    fn list_mode_does_not_require_a_port() {
        let options = run_options(&["--list"]);
        assert!(options.list);
        assert!(options.ports.is_empty());

        let options = run_options(&["--list", "--json"]);
        assert!(options.list);
        assert!(options.json);
    }

    #[test]
    fn parses_output_flags() {
        let options = run_options(&["--json", "3000"]);
        assert!(options.json);
        assert!(!options.quiet);

        let options = run_options(&["-q", "3000"]);
        assert!(options.quiet);
        assert!(!options.json);
    }

    #[test]
    fn parses_skip_protected() {
        let options = run_options(&["--skip-protected", "3000"]);
        assert!(options.skip_protected);
    }

    #[test]
    fn help_and_version_do_not_require_a_port() {
        assert_eq!(parse_args(&["--help"]), Ok(Command::Help));
        assert_eq!(parse_args(&["-V"]), Ok(Command::Version));
    }

    #[test]
    fn help_documents_core_behavior() {
        let help = help();
        assert!(help.contains("Usage:"));
        assert!(help.contains("--dry-run"));
        assert!(help.contains("--json"));
        assert!(help.contains("--list"));
        assert!(help.contains("--quiet"));
        assert!(help.contains("--skip-protected"));
        assert!(help.contains("SIGTERM"));
        assert!(help.contains("Exit codes:"));
    }
}
