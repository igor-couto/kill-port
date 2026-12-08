//! Single source of truth for the command-line surface.
//!
//! Parsing, `--help`, the man page and the shell completions all describe the
//! same flags. The tables in this module drive parsing and help output, and the
//! tests at the bottom fail when `docs/killport.1` or a completion script no
//! longer matches them.

pub(crate) const NAME: &str = env!("CARGO_PKG_NAME");

pub(crate) const TAGLINE: &str = "Free TCP ports by terminating the processes listening on them.";

pub(crate) const PORT: &str = "<PORT>...";
pub(crate) const PORT_HELP: &str = "TCP port or range to free (1-65535)";

pub(crate) const DEFAULT_TIMEOUT_SECS: u64 = 5;
pub(crate) const MAX_TIMEOUT_SECS: u64 = 3_600;

pub(crate) const NOTES: &str = "Ports may be given as separate arguments, as ranges such as \
3000-3010, or as comma-separated lists. Linux sends SIGTERM first and escalates to SIGKILL \
after the timeout. Windows terminates matching processes immediately. Only TCP listener \
sockets are considered.";

pub(crate) const EXIT_CODES: &[(u8, &str)] = &[
    (0, "Every requested port is free"),
    (1, "A requested port could not be freed"),
    (2, "Invalid command-line usage"),
];

const HELP_WIDTH: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlagId {
    DryRun,
    Json,
    List,
    Quiet,
    SkipProtected,
    Timeout,
    Help,
    Version,
}

pub(crate) struct FlagSpec {
    pub(crate) id: FlagId,
    pub(crate) short: Option<char>,
    pub(crate) long: &'static str,
    /// Placeholder for the option's value, or `None` when it takes no value.
    pub(crate) value: Option<&'static str>,
    pub(crate) help: &'static str,
}

impl FlagSpec {
    /// Renders the leftmost column of `--help`, for example `-n, --dry-run`.
    pub(crate) fn label(&self) -> String {
        let mut label = match self.short {
            Some(short) => format!("-{short}, --{}", self.long),
            None => format!("    --{}", self.long),
        };
        if let Some(value) = self.value {
            label.push_str(&format!(" <{value}>"));
        }
        label
    }
}

/// The flags in the order they appear in `--help` and the man page.
pub(crate) const FLAGS: &[FlagSpec] = &[
    FlagSpec {
        id: FlagId::DryRun,
        short: Some('n'),
        long: "dry-run",
        value: None,
        help: "List matching processes without terminating them",
    },
    FlagSpec {
        id: FlagId::Json,
        short: None,
        long: "json",
        value: None,
        help: "Print machine-readable JSON instead of the text output",
    },
    FlagSpec {
        id: FlagId::List,
        short: None,
        long: "list",
        value: None,
        help: "List every process listening on a TCP port and exit",
    },
    FlagSpec {
        id: FlagId::Quiet,
        short: Some('q'),
        long: "quiet",
        value: None,
        help: "Print nothing on success; errors still go to standard error",
    },
    FlagSpec {
        id: FlagId::SkipProtected,
        short: None,
        long: "skip-protected",
        value: None,
        help: "Skip protected processes and terminate the others",
    },
    FlagSpec {
        id: FlagId::Timeout,
        short: None,
        long: "timeout",
        value: Some("SECS"),
        help: "Seconds to wait for the port to close before forcing an exit (0-3600) [default: 5]",
    },
    FlagSpec {
        id: FlagId::Help,
        short: Some('h'),
        long: "help",
        value: None,
        help: "Print help",
    },
    FlagSpec {
        id: FlagId::Version,
        short: Some('V'),
        long: "version",
        value: None,
        help: "Print version",
    },
];

pub(crate) fn render_help() -> String {
    let mut text = String::new();

    text.push_str(TAGLINE);
    text.push_str("\n\nUsage:\n  ");
    text.push_str(NAME);
    text.push_str(" [OPTIONS] ");
    text.push_str(PORT);

    text.push_str("\n\nArguments:\n");
    push_entry(&mut text, PORT, PORT_HELP, PORT.len());

    text.push_str("\nOptions:\n");
    let label_width = FLAGS
        .iter()
        .map(|flag| flag.label().chars().count())
        .max()
        .unwrap_or(0);
    for flag in FLAGS {
        let label = flag.label();
        push_entry(&mut text, &label, flag.help, label_width);
    }

    text.push('\n');
    push_wrapped(&mut text, NOTES, "", "");

    text.push_str("\nExit codes:\n");
    for (code, meaning) in EXIT_CODES {
        text.push_str(&format!("  {code}  {meaning}\n"));
    }

    text
}

/// Writes `label`, padded to `width`, followed by the wrapped help text.
fn push_entry(out: &mut String, label: &str, help: &str, width: usize) {
    let mut first = format!("  {label}");
    first.push_str(&" ".repeat(width.saturating_sub(label.chars().count()) + 2));
    let indent = " ".repeat(first.chars().count());
    push_wrapped(out, help, &first, &indent);
}

/// Word-wraps `text` at [`HELP_WIDTH`], indenting continuation lines.
fn push_wrapped(out: &mut String, text: &str, first: &str, rest: &str) {
    let mut line = String::from(first);
    let mut empty = true;

    for word in text.split_whitespace() {
        let separator = usize::from(!empty);
        if !empty && line.chars().count() + separator + word.chars().count() > HELP_WIDTH {
            out.push_str(line.trim_end());
            out.push('\n');
            line.clear();
            line.push_str(rest);
            line.push_str(word);
        } else {
            if !empty {
                line.push(' ');
            }
            line.push_str(word);
        }
        empty = false;
    }

    out.push_str(line.trim_end());
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const MAN_PAGE: &str = include_str!("../../docs/killport.1");
    const BASH: &str = include_str!("../../completions/killport.bash");
    const ZSH: &str = include_str!("../../completions/_killport");
    const FISH: &str = include_str!("../../completions/killport.fish");
    const POWERSHELL: &str = include_str!("../../completions/killport.ps1");

    fn spec_flags() -> BTreeSet<String> {
        FLAGS.iter().map(|flag| flag.long.to_string()).collect()
    }

    /// Collects every `--flag` token. Roff escapes are normalized first, so the
    /// man page can keep using `\-` to stop hyphens breaking across lines.
    fn long_flags(text: &str) -> BTreeSet<String> {
        let bytes = text.as_bytes();
        let mut flags = BTreeSet::new();
        let mut index = 0;

        while index + 2 < bytes.len() {
            if bytes[index] == b'-'
                && bytes[index + 1] == b'-'
                && bytes[index + 2].is_ascii_lowercase()
            {
                let start = index + 2;
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_lowercase()
                        || bytes[end].is_ascii_digit()
                        || bytes[end] == b'-')
                {
                    end += 1;
                }
                flags.insert(text[start..end].to_string());
                index = end;
            } else {
                index += 1;
            }
        }

        flags
    }

    fn normalize_roff(text: &str) -> String {
        text.replace("\r\n", "\n")
            .replace("\\-", "-")
            .replace("\\fB", "")
            .replace("\\fR", "")
            .replace("\\fI", "")
            .replace("\\fP", "")
    }

    /// Fish spells long options as `-l dry-run` rather than `--dry-run`.
    fn fish_flags(text: &str) -> BTreeSet<String> {
        let mut flags = BTreeSet::new();
        let mut tokens = text.split_whitespace();

        while let Some(token) = tokens.next() {
            if token == "-l" || token == "--long-option" {
                if let Some(flag) = tokens.next() {
                    flags.insert(flag.trim_matches(|ch| ch == '\'' || ch == '"').to_string());
                }
            }
        }

        flags
    }

    #[test]
    fn help_lists_every_flag_and_exit_code() {
        let help = render_help();

        for flag in FLAGS {
            let label = flag.label();
            assert!(help.contains(&label), "help omits {label:?}");
        }
        for (_, meaning) in EXIT_CODES {
            assert!(help.contains(meaning), "help omits {meaning:?}");
        }
        assert!(help.contains(TAGLINE));
        assert!(help.contains(PORT));
        assert!(help.contains(PORT_HELP));
        assert!(help.contains("Exit codes:"));
    }

    #[test]
    fn help_fits_eighty_columns() {
        for line in render_help().lines() {
            assert!(
                line.chars().count() <= HELP_WIDTH,
                "help line is wider than {HELP_WIDTH} columns: {line:?}"
            );
        }
    }

    #[test]
    fn help_uses_the_parser_timeout_bounds() {
        let help = render_help();
        assert!(help.contains(&format!("0-{MAX_TIMEOUT_SECS}")));
        assert!(help.contains(&format!("[default: {DEFAULT_TIMEOUT_SECS}]")));
    }

    #[test]
    fn man_page_matches_the_flag_table() {
        let man = normalize_roff(MAN_PAGE);

        assert_eq!(
            long_flags(&man),
            spec_flags(),
            "docs/killport.1 must document exactly the flags in src/cli/spec.rs"
        );
        assert!(
            man.contains(TAGLINE),
            "docs/killport.1 is missing the tagline"
        );
        assert!(man.contains(PORT), "docs/killport.1 is missing {PORT:?}");
        assert!(
            man.contains(PORT_HELP),
            "docs/killport.1 is missing the port description"
        );
        assert!(
            man.contains(&format!("0-{MAX_TIMEOUT_SECS}")),
            "docs/killport.1 is missing the timeout range"
        );
        assert!(
            man.contains(&format!("default {DEFAULT_TIMEOUT_SECS}")),
            "docs/killport.1 is missing the timeout default"
        );

        for (code, meaning) in EXIT_CODES {
            assert!(
                man.contains(meaning),
                "docs/killport.1 is missing exit code {code}: {meaning}"
            );
            assert!(
                man.contains(&format!(".B {code}\n")),
                "docs/killport.1 is missing the exit code {code} entry"
            );
        }
    }

    #[test]
    fn completion_scripts_match_the_flag_table() {
        let expected = spec_flags();

        assert_eq!(
            long_flags(BASH),
            expected,
            "completions/killport.bash must complete exactly the flags in src/cli/spec.rs"
        );
        assert_eq!(
            long_flags(ZSH),
            expected,
            "completions/_killport must complete exactly the flags in src/cli/spec.rs"
        );
        assert_eq!(
            fish_flags(FISH),
            expected,
            "completions/killport.fish must complete exactly the flags in src/cli/spec.rs"
        );
        assert_eq!(
            long_flags(POWERSHELL),
            expected,
            "completions/killport.ps1 must complete exactly the flags in src/cli/spec.rs"
        );
    }
}
