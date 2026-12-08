#!/usr/bin/env bash
#
# build-repo.sh - build or update the signed APT repository for killport.
#
# The script takes a working tree that is (or will become) the published APT
# repository root, copies the supplied .deb files into a Debian pool layout,
# regenerates the Packages indices and the Release file with apt-ftparchive,
# signs the Release file with GnuPG (Release.gpg + InRelease), exports the
# public key, and writes a small user-facing index.html plus .nojekyll.
#
# It is safe to re-run: packages that are already in the pool (for example
# older versions) are kept, and stamps of the current version are overwritten.
#
# Requirements: bash, apt-utils (apt-ftparchive), gnupg (gpg), gzip,
# coreutils, dpkg (dpkg-deb). All of them are present on a stock Debian or
# Ubuntu installation.
#
# Usage:
#   build-repo.sh --repo-dir DIR --debs-dir DIR [OPTIONS]
#
# See --help for the full list of options.
#
set -euo pipefail

PROG="$(basename "$0")"

die() {
    printf '%s: error: %s\n' "$PROG" "$*" >&2
    exit 1
}

log() {
    printf '%s: %s\n' "$PROG" "$*" >&2
}

usage() {
    cat <<'EOF'
Usage: build-repo.sh --repo-dir DIR --debs-dir DIR [OPTIONS]

Build or update the signed killport APT repository.

Required:
  --repo-dir DIR       Working tree that holds the repository (dists/, pool/,
                       index.html). It must already exist; it is modified in
                       place.
  --debs-dir DIR       Directory containing the .deb files to add.

Options:
  --version VERSION    Release version to advertise (for example 0.1.0). When
                       given, at least one supplied .deb must carry a matching
                       Debian version. Default: derived from the packages.
  --package NAME       Source/binary package name. Default: killport
  --component NAME     APT component. Default: main
  --suite NAME         APT suite (also used as the dists/ directory). Default: stable
  --codename NAME      Release Codename field. Default: stable
  --origin NAME        Release Origin field. Default: killport
  --label NAME         Release Label field. Default: killport
  --base-url URL       Public base URL of the repository, used in index.html.
                       Default: https://igor-couto.github.io/kill-port
  --key-id ID          GnuPG key id/fingerprint used for signing and export.
                       Default: the first secret key in the keyring.
  --description TEXT   Release Description field.
  -h, --help           Show this help.

Environment:
  GPG_PASSPHRASE       Passphrase of the signing key. Omit for an unprotected
                       key. Never pass it on the command line.
  GNUPGHOME            Optional GnuPG home directory (honoured by gpg itself).

Examples:
  GPG_PASSPHRASE=... build-repo.sh \
      --repo-dir _site --debs-dir debs --version 0.1.0
EOF
}

# ---------------------------------------------------------------------------
# Argument parsing
# ---------------------------------------------------------------------------

REPO_DIR=""
DEBS_DIR=""
VERSION=""
PACKAGE="killport"
COMPONENT="main"
SUITE="stable"
CODENAME="stable"
ORIGIN="killport"
LABEL="killport"
BASE_URL="https://igor-couto.github.io/kill-port"
KEY_ID=""
DESCRIPTION="killport - free a TCP port by terminating the processes listening on it"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --repo-dir)
            [ "$#" -ge 2 ] || die "--repo-dir requires a value"
            REPO_DIR="$2"
            shift 2
            ;;
        --debs-dir)
            [ "$#" -ge 2 ] || die "--debs-dir requires a value"
            DEBS_DIR="$2"
            shift 2
            ;;
        --version)
            [ "$#" -ge 2 ] || die "--version requires a value"
            VERSION="$2"
            shift 2
            ;;
        --package)
            [ "$#" -ge 2 ] || die "--package requires a value"
            PACKAGE="$2"
            shift 2
            ;;
        --component)
            [ "$#" -ge 2 ] || die "--component requires a value"
            COMPONENT="$2"
            shift 2
            ;;
        --suite)
            [ "$#" -ge 2 ] || die "--suite requires a value"
            SUITE="$2"
            shift 2
            ;;
        --codename)
            [ "$#" -ge 2 ] || die "--codename requires a value"
            CODENAME="$2"
            shift 2
            ;;
        --origin)
            [ "$#" -ge 2 ] || die "--origin requires a value"
            ORIGIN="$2"
            shift 2
            ;;
        --label)
            [ "$#" -ge 2 ] || die "--label requires a value"
            LABEL="$2"
            shift 2
            ;;
        --base-url)
            [ "$#" -ge 2 ] || die "--base-url requires a value"
            BASE_URL="${2%/}"
            shift 2
            ;;
        --key-id)
            [ "$#" -ge 2 ] || die "--key-id requires a value"
            KEY_ID="$2"
            shift 2
            ;;
        --description)
            [ "$#" -ge 2 ] || die "--description requires a value"
            DESCRIPTION="$2"
            shift 2
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            die "unknown argument: $1 (try --help)"
            ;;
    esac
done

[ -n "$REPO_DIR" ] || die "--repo-dir is required (try --help)"
[ -n "$DEBS_DIR" ] || die "--debs-dir is required (try --help)"
[ -d "$REPO_DIR" ] || die "repository directory does not exist: $REPO_DIR"
[ -d "$DEBS_DIR" ] || die "packages directory does not exist: $DEBS_DIR"

for tool in apt-ftparchive gpg gzip dpkg-deb; do
    command -v "$tool" >/dev/null 2>&1 ||
        die "required tool not found in PATH: $tool (install apt-utils gnupg dpkg)"
done

# Keep every generated ordering independent of the caller's locale.
export LC_ALL=C
export TZ=UTC

# ---------------------------------------------------------------------------
# Payload (.deb) discovery
# ---------------------------------------------------------------------------

deb_field() {
    # deb_field <file> <field>; prints nothing when dpkg-deb cannot parse it.
    dpkg-deb -f "$1" "$2" 2>/dev/null || true
}

deb_arch() {
    local deb="$1" arch
    arch="$(deb_field "$deb" Architecture)"
    if [ -z "$arch" ]; then
        # Fall back to the conventional nfpm/dpkg file name:
        # <package>_<version>-<release>_<arch>.deb
        arch="${deb%.deb}"
        arch="${arch##*_}"
    fi
    [ -n "$arch" ] || die "cannot determine architecture of $deb"
    printf '%s' "$arch"
}

DEBS=()
while IFS= read -r deb; do
    [ -n "$deb" ] && DEBS+=("$deb")
done < <(find "$DEBS_DIR" -maxdepth 1 -type f -name '*.deb' -print | sort)

[ "${#DEBS[@]}" -gt 0 ] || die "no .deb files found in $DEBS_DIR"

SUPPLIED_VERSIONS=()
MATCHING_VERSION=0
for deb in "${DEBS[@]}"; do
    debver="$(deb_field "$deb" Version)"
    [ -n "$debver" ] || die "cannot read the Version field of $deb"
    SUPPLIED_VERSIONS+=("$debver")
    if [ -n "$VERSION" ] && [ "${debver%%-*}" = "$VERSION" ]; then
        MATCHING_VERSION=1
    fi
done

if [ -n "$VERSION" ] && [ "$MATCHING_VERSION" -ne 1 ]; then
    die "--version $VERSION does not match any supplied package version (${SUPPLIED_VERSIONS[*]})"
fi
if [ -z "$VERSION" ]; then
    VERSION="${SUPPLIED_VERSIONS[0]%%-*}"
fi

# ---------------------------------------------------------------------------
# Pool layout
# ---------------------------------------------------------------------------

POOL_REL="pool/$COMPONENT/${PACKAGE:0:1}/$PACKAGE"
POOL_DIR="$REPO_DIR/$POOL_REL"
DIST_DIR="$REPO_DIR/dists/$SUITE"
COMPONENT_DIR="$DIST_DIR/$COMPONENT"

mkdir -p "$POOL_DIR" "$COMPONENT_DIR"

for deb in "${DEBS[@]}"; do
    log "adding $(basename "$deb")"
    cp -f "$deb" "$POOL_DIR/"
done

# Every architecture that appears anywhere in the pool, not just the newly
# supplied packages, so older versions keep their indices consistent.
POOL_DEBS=()
while IFS= read -r deb; do
    [ -n "$deb" ] && POOL_DEBS+=("$deb")
done < <(find "$POOL_DIR" -maxdepth 1 -type f -name '*.deb' -print | sort)

declare -A SEEN_ARCH=()
ARCHES=()
for deb in "${POOL_DEBS[@]}"; do
    arch="$(deb_arch "$deb")"
    if [ -z "${SEEN_ARCH[$arch]:-}" ]; then
        SEEN_ARCH[$arch]=1
        ARCHES+=("$arch")
    fi
done
# `Architecture: all` packages are listed in every architecture-specific
# index, so the repository does not advertise the pseudo-architecture "all".
REAL_ARCHES=()
for arch in "${ARCHES[@]}"; do
    [ "$arch" = "all" ] || REAL_ARCHES+=("$arch")
done
[ "${#REAL_ARCHES[@]}" -gt 0 ] ||
    die "no architecture-specific packages found in $POOL_DIR"
ARCHES=("${REAL_ARCHES[@]}")

# ---------------------------------------------------------------------------
# Packages indices
# ---------------------------------------------------------------------------

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/killport-apt.XXXXXX")"
cleanup() {
    rm -rf "$WORK_DIR"
}
trap cleanup EXIT INT TERM

ALL_STANZAS="$WORK_DIR/all-stanzas"
log "indexing pool/$COMPONENT"
(
    cd "$REPO_DIR"
    apt-ftparchive packages "pool/$COMPONENT"
) >"$ALL_STANZAS"

[ -s "$ALL_STANZAS" ] || die "apt-ftparchive produced no package stanzas"

# Split the combined index by Architecture, sort the stanzas by package and
# version so a rebuild of an unchanged repository is byte-for-byte stable, and
# duplicate Architecture: all packages into every architecture index.
write_packages_index() {
    local out="$1" want="$2" split_dir
    split_dir="$(mktemp -d "$WORK_DIR/stanzas.XXXXXX")"
    awk -v want="$want" -v outdir="$split_dir" '
        BEGIN { RS = ""; FS = "\n" }
        {
            arch = ""
            pkg = ""
            ver = ""
            for (i = 1; i <= NF; i++) {
                if ($i ~ /^Architecture: /) {
                    arch = substr($i, 15)
                    gsub(/[ \t\r]/, "", arch)
                } else if ($i ~ /^Package: /) {
                    pkg = substr($i, 10)
                    gsub(/[^A-Za-z0-9.+_-]/, "_", pkg)
                } else if ($i ~ /^Version: /) {
                    ver = substr($i, 10)
                    gsub(/[^A-Za-z0-9.+_:~-]/, "_", ver)
                }
            }
            if (pkg == "") next
            if (arch != want && arch != "all") next
            name = outdir "/" pkg "__" ver "__" NR
            printf "%s\n\n", $0 > name
            close(name)
        }
    ' "$ALL_STANZAS"
    cat "$split_dir"/* >"$out"
    rm -rf "$split_dir"
}

for arch in "${ARCHES[@]}"; do
    index_dir="$COMPONENT_DIR/binary-$arch"
    mkdir -p "$index_dir"
    log "writing dists/$SUITE/$COMPONENT/binary-$arch/Packages"
    write_packages_index "$index_dir/Packages" "$arch"
    [ -s "$index_dir/Packages" ] || die "empty Packages index for architecture $arch"
    gzip -9n -c "$index_dir/Packages" >"$index_dir/Packages.gz"
done

# ---------------------------------------------------------------------------
# Release file
# ---------------------------------------------------------------------------

# The Release file must not list itself or its own signatures, so drop stale
# ones first and generate the new Release outside the scanned tree: a file that
# already exists there would be checksummed as if it were an index.
rm -f "$DIST_DIR/Release" "$DIST_DIR/Release.gpg" "$DIST_DIR/InRelease"

ARCH_LIST="$(printf '%s\n' "${ARCHES[@]}" | sort | tr '\n' ' ')"
ARCH_LIST="${ARCH_LIST% }"

log "generating dists/$SUITE/Release"
apt-ftparchive \
    -o "APT::FTPArchive::Release::Origin=$ORIGIN" \
    -o "APT::FTPArchive::Release::Label=$LABEL" \
    -o "APT::FTPArchive::Release::Suite=$SUITE" \
    -o "APT::FTPArchive::Release::Codename=$CODENAME" \
    -o "APT::FTPArchive::Release::Architectures=$ARCH_LIST" \
    -o "APT::FTPArchive::Release::Components=$COMPONENT" \
    -o "APT::FTPArchive::Release::Description=$DESCRIPTION" \
    release "$DIST_DIR" >"$WORK_DIR/Release"
mv -f "$WORK_DIR/Release" "$DIST_DIR/Release"

[ -s "$DIST_DIR/Release" ] || die "apt-ftparchive produced an empty Release file"

# ---------------------------------------------------------------------------
# Signing and public key export
# ---------------------------------------------------------------------------

resolve_key_id() {
    if [ -n "$KEY_ID" ]; then
        printf '%s' "$KEY_ID"
        return 0
    fi
    gpg --batch --with-colons --list-secret-keys 2>/dev/null |
        awk -F: '$1 == "sec" && key == "" { key = $5 } END { if (key != "") print key; else exit 1 }'
}

SIGNING_KEY="$(resolve_key_id)" || die "no usable secret GnuPG key found (import one or pass --key-id)"
[ -n "$SIGNING_KEY" ] || die "could not resolve a signing key"

GPG_SIGN_ARGS=(--batch --yes --pinentry-mode loopback)
if [ -n "${GPG_PASSPHRASE:-}" ]; then
    GPG_SIGN_ARGS+=(--passphrase "$GPG_PASSPHRASE")
fi
GPG_SIGN_ARGS+=(--local-user "$SIGNING_KEY")

log "signing Release (key $SIGNING_KEY)"
gpg "${GPG_SIGN_ARGS[@]}" --armor --detach-sign \
    --output "$DIST_DIR/Release.gpg" "$DIST_DIR/Release"
gpg "${GPG_SIGN_ARGS[@]}" --clearsign \
    --output "$DIST_DIR/InRelease" "$DIST_DIR/Release"

for sig in "$DIST_DIR/Release.gpg" "$DIST_DIR/InRelease"; do
    [ -s "$sig" ] || die "signature file is empty: $sig"
done

KEYRING_OUT="$REPO_DIR/$PACKAGE.gpg"
KEYRING_ASC="$REPO_DIR/$PACKAGE.asc"
# Debian convention: .gpg is a binary keyring (usable by apt as-is), .asc is
# the ASCII-armored copy for people who prefer to run gpg --dearmor themselves.
gpg --batch --export "$SIGNING_KEY" >"$KEYRING_OUT"
gpg --batch --armor --export "$SIGNING_KEY" >"$KEYRING_ASC"
[ -s "$KEYRING_OUT" ] || die "failed to export the binary keyring to $KEYRING_OUT"
[ -s "$KEYRING_ASC" ] || die "failed to export the armored key to $KEYRING_ASC"
gpg --batch --show-keys --with-colons "$KEYRING_OUT" >/dev/null 2>&1 ||
    die "exported keyring is not a valid binary OpenPGP keyring: $KEYRING_OUT"

KEY_FINGERPRINT="$(gpg --batch --with-colons --list-keys "$SIGNING_KEY" 2>/dev/null |
    awk -F: '$1 == "fpr" { print $10; exit }')"
KEY_FINGERPRINT="${KEY_FINGERPRINT:-$SIGNING_KEY}"

# ---------------------------------------------------------------------------
# User-facing index.html and .nojekyll
# ---------------------------------------------------------------------------

log "writing index.html"

VERSIONS=()
for deb in "${POOL_DEBS[@]}"; do
    ver="$(deb_field "$deb" Version)"
    [ -n "$ver" ] || continue
    already=""
    for known in "${VERSIONS[@]:-}"; do
        [ "$known" = "$ver" ] && already=1 && break
    done
    [ -n "$already" ] || VERSIONS+=("$ver")
done
if [ "${#VERSIONS[@]}" -gt 0 ]; then
    mapfile -t VERSIONS < <(printf '%s\n' "${VERSIONS[@]}" | sort -V)
fi

VERSION_ITEMS=""
for ver in "${VERSIONS[@]:-}"; do
    [ -n "$ver" ] || continue
    links=""
    for deb in "${POOL_DEBS[@]}"; do
        debver="$(deb_field "$deb" Version)"
        [ "$debver" = "$ver" ] || continue
        arch="$(deb_arch "$deb")"
        href="$POOL_REL/$(basename "$deb")"
        links="$links<a href=\"$href\">$arch</a> "
    done
    VERSION_ITEMS="$VERSION_ITEMS
      <li><code>$PACKAGE $ver</code> &mdash; ${links% }</li>"
done

cat >"$REPO_DIR/index.html" <<EOF
<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>$PACKAGE APT repository</title>
<style>
  body { font-family: system-ui, -apple-system, "Segoe UI", sans-serif; line-height: 1.55;
         max-width: 52rem; margin: 2rem auto; padding: 0 1rem; color: #1f2328; }
  code, pre { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
  pre { background: #f6f8fa; border: 1px solid #d0d7de; border-radius: 6px;
        padding: 0.9rem 1rem; overflow-x: auto; }
  h1, h2 { border-bottom: 1px solid #d8dee4; padding-bottom: 0.3rem; }
  .note { background: #fff8c5; border: 1px solid #d4a72c; border-radius: 6px;
          padding: 0.75rem 1rem; }
</style>
</head>
<body>
<h1>$PACKAGE APT repository</h1>

<p>Signed APT repository for <a href="https://github.com/igor-couto/kill-port">$PACKAGE</a>,
published from the <code>$SUITE</code> suite. Supported architectures:
<code>$ARCH_LIST</code>.</p>

<h2>Install</h2>
<pre><code># 1. Download the repository signing key (binary keyring)
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL $BASE_URL/$PACKAGE.gpg | sudo tee /etc/apt/keyrings/$PACKAGE.gpg &gt; /dev/null
sudo chmod 0644 /etc/apt/keyrings/$PACKAGE.gpg

# 2. Add the repository (one-line format)
echo "deb [signed-by=/etc/apt/keyrings/$PACKAGE.gpg] $BASE_URL $SUITE $COMPONENT" \\
  | sudo tee /etc/apt/sources.list.d/$PACKAGE.list &gt; /dev/null

# 3. Install
sudo apt update
sudo apt install $PACKAGE</code></pre>

<p><code>$PACKAGE.gpg</code> is the binary keyring apt needs. If you prefer to
import the ASCII-armored copy instead, run
<code>curl -fsSL $BASE_URL/$PACKAGE.asc | sudo gpg --dearmor -o /etc/apt/keyrings/$PACKAGE.gpg</code>.</p>

<p>Deb822 equivalent for <code>/etc/apt/sources.list.d/$PACKAGE.sources</code>:</p>
<pre><code>Types: deb
URIs: $BASE_URL
Suites: $SUITE
Components: $COMPONENT
Signed-By: /etc/apt/keyrings/$PACKAGE.gpg</code></pre>

<h2>Available versions</h2>
<ul>$VERSION_ITEMS
</ul>

<h2>Details</h2>
<ul>
  <li>Suite: <code>$SUITE</code> (codename <code>$CODENAME</code>)</li>
  <li>Component: <code>$COMPONENT</code></li>
  <li>Architectures: <code>$ARCH_LIST</code></li>
  <li>Signing key fingerprint: <code>$KEY_FINGERPRINT</code>
      (<a href="$PACKAGE.gpg"><code>$PACKAGE.gpg</code></a> binary,
       <a href="$PACKAGE.asc"><code>$PACKAGE.asc</code></a> armored)</li>
  <li>Repository metadata: <a href="dists/$SUITE/Release"><code>dists/$SUITE/Release</code></a></li>
</ul>

<p class="note">This repository only serves the package above. Keep it pinned or
limited with a <code>Signed-By</code> keyring as shown; never add it to
<code>/etc/apt/trusted.gpg.d</code>.</p>
</body>
</html>
EOF

: >"$REPO_DIR/.nojekyll"

# ---------------------------------------------------------------------------
# Summary
# ---------------------------------------------------------------------------

INDEXED_COUNT="$(grep -c '^Package: ' "$ALL_STANZAS" || true)"
DEB_COUNT="$(find "$POOL_DIR" -maxdepth 1 -type f -name '*.deb' | wc -l | tr -d ' ')"

cat >&2 <<EOF

$PROG: done
  repository:      $REPO_DIR
  version:         $VERSION
  packages added:  ${#DEBS[@]} (pool now holds $DEB_COUNT package file(s))
  index stanzas:   $INDEXED_COUNT
  architectures:   $ARCH_LIST
  suite/component: $SUITE/$COMPONENT
  signing key:     $KEY_FINGERPRINT
  published files:
    dists/$SUITE/{Release,Release.gpg,InRelease}
    dists/$SUITE/$COMPONENT/binary-*/Packages(.gz)
    $PACKAGE.gpg (binary keyring), $PACKAGE.asc (armored)
    index.html, .nojekyll
  verify locally:
    echo "deb [signed-by=/etc/apt/keyrings/$PACKAGE.gpg] $BASE_URL $SUITE $COMPONENT" \\
      | sudo tee /etc/apt/sources.list.d/$PACKAGE.list
    sudo apt update
EOF
