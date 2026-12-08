#!/bin/sh
# killport installer.
#
# Usage:
#   curl -fsSL https://igor-couto.github.io/kill-port/install.sh | sh
#   curl -fsSL https://igor-couto.github.io/kill-port/install.sh | sh -s -- --version 0.2.0
#
# Downloads the Linux release archive for this machine, verifies its SHA256
# checksum against the signed SHA256SUMS file, and installs the binary, man
# page, and shell completions. Nothing is installed unless verification passes.

set -eu

REPO="igor-couto/kill-port"
RELEASES="https://github.com/$REPO/releases"
DEFAULT_VERSION="latest"

# Primary key of "killport Releases <releases@igorcouto.com>".
# Rotating the release key requires updating this script.
KEY_FINGERPRINT="CECBB368C40DC6DFE80D1B393D4C31F6FEA874C0"

usage() {
    cat <<'EOF'
Usage: install.sh [--version VERSION] [--prefix DIR] [--dry-run] [--help]

Install killport from a signed GitHub release.

Options:
  --version VERSION  Release to install, e.g. 0.2.0 or v0.2.0 (default: latest)
  --prefix DIR       Install prefix (default: $HOME/.local, or /usr/local as root)
  --dry-run          Download and verify, then print what would be installed
  -h, --help         Show this help

Environment:
  PREFIX             Same as --prefix
  VERSION            Same as --version

Verification is mandatory: SHA256SUMS must carry a valid signature from the
killport release key, and the archive must match its checksum.
EOF
}

die() {
    printf 'install.sh: error: %s\n' "$*" >&2
    exit 1
}

info() {
    printf '%s\n' "$*"
}

need() {
    command -v "$1" >/dev/null 2>&1 || die "required command not found: $1"
}

version="${VERSION:-$DEFAULT_VERSION}"
prefix="${PREFIX:-}"
dry_run=0

while [ $# -gt 0 ]; do
    case "$1" in
        --version)
            [ $# -ge 2 ] || die "--version requires a value"
            version="$2"
            shift 2
            ;;
        --version=*)
            version="${1#*=}"
            shift
            ;;
        --prefix)
            [ $# -ge 2 ] || die "--prefix requires a value"
            prefix="$2"
            shift 2
            ;;
        --prefix=*)
            prefix="${1#*=}"
            shift
            ;;
        --dry-run)
            dry_run=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            die "unknown argument: $1 (try --help)"
            ;;
    esac
done

if [ -z "$prefix" ]; then
    if [ "$(id -u)" -eq 0 ]; then
        prefix="/usr/local"
    else
        [ -n "${HOME:-}" ] || die "HOME is not set; pass --prefix"
        prefix="$HOME/.local"
    fi
fi

case "$(uname -s)" in
    Linux) ;;
    Darwin)
        die "macOS binaries are not published; build from source instead"
        ;;
    *)
        die "unsupported operating system: $(uname -s); killport publishes Linux and Windows binaries"
        ;;
esac

case "$(uname -m)" in
    x86_64|amd64)
        platform="linux-x86_64"
        ;;
    aarch64|arm64)
        platform="linux-aarch64"
        ;;
    armv7l|armv7)
        platform="linux-armv7"
        ;;
    riscv64)
        platform="linux-riscv64"
        ;;
    *)
        die "unsupported architecture: $(uname -m)"
        ;;
esac

need curl
need tar
need gpg
need awk
need grep
need mktemp
if ! command -v sha256sum >/dev/null 2>&1 && ! command -v shasum >/dev/null 2>&1; then
    die "required command not found: sha256sum or shasum"
fi

if [ "$version" = "latest" ]; then
    effective="$(curl -fsSL --proto '=https' --tlsv1.2 -o /dev/null -w '%{url_effective}' "$RELEASES/latest")" \
        || die "could not resolve the latest release"
    case "$effective" in
        */releases/tag/v*)
            version="${effective##*/tag/v}"
            ;;
        *)
            die "could not parse the latest release from '$effective'"
            ;;
    esac
fi
version="${version#v}"
printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$' \
    || die "invalid version: $version (expected X.Y.Z)"

umask 077
tmp="$(mktemp -d "${TMPDIR:-/tmp}/killport.XXXXXX")"
cleanup() {
    rm -rf "$tmp"
}
trap cleanup 0
trap 'cleanup; exit 1' 1 2 15

download() {
    url="$1"
    destination="$2"
    curl -fsSL --proto '=https' --tlsv1.2 --retry 3 --retry-delay 1 \
        --connect-timeout 15 -o "$destination" "$url" \
        || die "failed to download $url"
}

tag="v$version"
base="$RELEASES/download/$tag"
archive="killport-$version-$platform.tar.gz"

info "Installing killport $version for $platform"
download "$base/SHA256SUMS" "$tmp/SHA256SUMS"
download "$base/SHA256SUMS.asc" "$tmp/SHA256SUMS.asc"
download "$base/$archive" "$tmp/$archive"

# The release key is embedded so verification does not depend on a second URL.
cat >"$tmp/killport-key.asc" <<'EOF'
-----BEGIN PGP PUBLIC KEY BLOCK-----

mDMEavw+ZhYJKwYBBAHaRw8BAQdAYgE00FNJJ+HVscB2xkRI6zulOToGiaUtfwtb
+mlGpy60KmtpbGxwb3J0IFJlbGVhc2VzIDxyZWxlYXNlc0BpZ29yY291dG8uY29t
Poi1BBMWCgBdFiEEzsuzaMQNxt/oDRs5PUwx9v6odMAFAmr8PmYbFIAAAAAABAAO
bWFudTIsMi41KzEuMTIsMiwxAhsDBQkDwmcABQsJCAcCAiICBhUKCQgLAgQWAgMB
Ah4HAheAAAoJED1MMfb+qHTAJbEA/RO7B5EXDa6FioEmKmgwig/1gghogfKpKZe8
5Tl4Qbb2AP4iUDyB6ktxMaoZ/d7QV4D6vIMqhRMccqFQoGQjHvQLCQ==
=G4Wp
-----END PGP PUBLIC KEY BLOCK-----
EOF

export GNUPGHOME="$tmp/gnupg"
mkdir -m 700 "$GNUPGHOME"
gpg --batch --quiet --import "$tmp/killport-key.asc" 2>/dev/null \
    || die "could not import the killport release key"
key_fingerprint="$(gpg --batch --with-colons --fingerprint 2>/dev/null \
    | awk -F: '/^fpr:/{print $10; exit}')"
[ "$key_fingerprint" = "$KEY_FINGERPRINT" ] \
    || die "unexpected release key fingerprint: ${key_fingerprint:-none}"

if ! gpg --batch --quiet --verify "$tmp/SHA256SUMS.asc" "$tmp/SHA256SUMS" \
    2>"$tmp/gpg-error"; then
    cat "$tmp/gpg-error" >&2
    die "release signature verification failed"
fi

expected="$(awk -v file="$archive" '$2 == file { print $1; exit }' "$tmp/SHA256SUMS")"
[ -n "$expected" ] || die "SHA256SUMS does not list $archive"
if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$tmp/$archive" | awk '{print $1}')"
else
    actual="$(shasum -a 256 "$tmp/$archive" | awk '{print $1}')"
fi
[ "$actual" = "$expected" ] || die "checksum mismatch for $archive"

if [ "$dry_run" -eq 1 ]; then
    info "Verified killport $version ($platform) against the signed SHA256SUMS."
    info "Dry run: would install to $prefix (binary: $prefix/bin/killport)."
    exit 0
fi

mkdir -p "$tmp/extract"
tar -xzf "$tmp/$archive" -C "$tmp/extract" \
    || die "could not extract $archive"
[ -f "$tmp/extract/killport" ] || die "archive does not contain the killport binary"

bin_dir="$prefix/bin"
if ! mkdir -p "$bin_dir" 2>/dev/null; then
    die "cannot create $bin_dir; run with sudo or pass --prefix \"\$HOME/.local\""
fi
cp "$tmp/extract/killport" "$bin_dir/killport" \
    || die "cannot write $bin_dir/killport"
chmod 0755 "$bin_dir/killport"

install_optional() {
    source_file="$1"
    destination="$2"
    [ -f "$source_file" ] || return 0
    mkdir -p "${destination%/*}" || die "cannot create ${destination%/*}"
    cp "$source_file" "$destination" || die "cannot write $destination"
    chmod 0644 "$destination"
}

install_optional "$tmp/extract/killport.1" \
    "$prefix/share/man/man1/killport.1"
install_optional "$tmp/extract/completions/killport.bash" \
    "$prefix/share/bash-completion/completions/killport"
install_optional "$tmp/extract/completions/_killport" \
    "$prefix/share/zsh/site-functions/_killport"
install_optional "$tmp/extract/completions/killport.fish" \
    "$prefix/share/fish/vendor_completions.d/killport.fish"

reported="$("$bin_dir/killport" --version 2>/dev/null || true)"
[ "$reported" = "killport $version" ] \
    || die "installed binary reported '${reported:-nothing}', expected 'killport $version'"

info ""
info "Installed killport $version to $bin_dir/killport"
if [ -f "$prefix/share/man/man1/killport.1" ]; then
    info "Man page: $prefix/share/man/man1/killport.1"
    info "Read it with: man killport"
    info "  if man cannot find it: MANPATH=\"$prefix/share/man:\$MANPATH\" man killport"
fi
if [ -f "$prefix/share/bash-completion/completions/killport" ]; then
    info "Completions: $prefix/share/bash-completion, $prefix/share/zsh, $prefix/share/fish"
fi

case ":${PATH:-}:" in
    *":$bin_dir:"*) ;;
    *)
        info ""
        info "Add $bin_dir to PATH:"
        info "  export PATH=\"$bin_dir:\$PATH\""
        ;;
esac
