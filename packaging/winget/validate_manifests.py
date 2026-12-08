#!/usr/bin/env python3
"""Validate rendered killport WinGet manifests without the WinGet client.

The GitHub Actions runner used by ``.github/workflows/publish-winget.yml`` may
not ship the ``winget`` client.  This script is the deterministic fallback used
in that case.  It checks the rendered multi-file manifest set the same way a
reviewer would:

* every file carries the ``yaml-language-server`` schema header and conforms to
  the official ``winget-manifest`` JSON schema for its manifest type;
* the three files agree on PackageIdentifier, PackageVersion and locale;
* the installer manifest declares the expected ``zip`` + ``portable`` nested
  installer layout for the x64 and arm64 Windows release assets;
* the installer SHA256 values are lowercase hex and, when the downloaded
  release assets are supplied, match their computed digests;
* the manifest files live at the path WinGet requires for the identifier and
  version (``manifests/i/IgorCouto/killport/<version>``);
* the metadata URLs in the locale manifest are reachable over HTTPS.

The authoritative check is still the winget-pkgs validation pipeline that runs
on the submitted pull request; this script only keeps CI dry runs deterministic
when the WinGet client is unavailable.  It is plain Python 3 (no third-party
modules are imported at module load time except PyYAML/jsonschema, which the
workflow installs at pinned versions).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

EXPECTED_PACKAGE_IDENTIFIER = "IgorCouto.killport"
EXPECTED_LOCALE = "en-US"
SCHEMA_VERSION = "1.28.0"
SCHEMA_URL_TEMPLATE = (
    "https://aka.ms/winget-manifest.{manifest_type}.{schema_version}.schema.json"
)
EXPECTED_FILES = {
    "version": f"{EXPECTED_PACKAGE_IDENTIFIER}.yaml",
    "installer": f"{EXPECTED_PACKAGE_IDENTIFIER}.installer.yaml",
    "defaultLocale": f"{EXPECTED_PACKAGE_IDENTIFIER}.locale.{EXPECTED_LOCALE}.yaml",
}
REMOTE_TIMEOUT_SECONDS = 30
REMOTE_ATTEMPTS = 3
HEX64 = re.compile(r"^[0-9a-f]{64}$")
URL_PATTERN = re.compile(r"^https://[^\s]+$")
TAG_PATTERN = re.compile(r"^[a-z0-9-]+$")
PLACEHOLDER_PATTERN = re.compile(r"__[A-Z0-9_]+__")
USER_AGENT = "killport-winget-ci/1.0 (+https://github.com/igor-couto/kill-port)"


class ValidationError(Exception):
    """Raised for a single manifest problem; collected and reported in bulk."""


def fetch(url: str) -> bytes:
    last_error: Exception | None = None
    for attempt in range(1, REMOTE_ATTEMPTS + 1):
        request = urllib.request.Request(
            url, headers={"User-Agent": USER_AGENT, "Accept": "*/*"}
        )
        try:
            with urllib.request.urlopen(request, timeout=REMOTE_TIMEOUT_SECONDS) as response:
                return response.read()
        except (urllib.error.URLError, TimeoutError, OSError) as error:  # noqa: PERF203
            last_error = error
            if attempt < REMOTE_ATTEMPTS:
                time.sleep(2 * attempt)
    raise ValidationError(f"could not fetch {url}: {last_error}")


def url_status(url: str) -> int:
    """Return the final HTTP status for a GET request, following redirects."""
    last_error: Exception | None = None
    for attempt in range(1, REMOTE_ATTEMPTS + 1):
        request = urllib.request.Request(
            url, headers={"User-Agent": USER_AGENT, "Accept": "*/*"}
        )
        try:
            with urllib.request.urlopen(request, timeout=REMOTE_TIMEOUT_SECONDS) as response:
                return response.status
        except urllib.error.HTTPError as error:
            return error.code
        except (urllib.error.URLError, TimeoutError, OSError) as error:  # noqa: PERF203
            last_error = error
            if attempt < REMOTE_ATTEMPTS:
                time.sleep(2 * attempt)
    raise ValidationError(f"could not reach {url}: {last_error}")


def load_yaml(path: Path):
    import yaml  # imported lazily so --help works even without dependencies

    return yaml.safe_load(path.read_text(encoding="utf-8"))


def check_schema(doc, manifest_type: str, problems: list[str]) -> None:
    import jsonschema

    url = SCHEMA_URL_TEMPLATE.format(
        manifest_type=manifest_type, schema_version=SCHEMA_VERSION
    )
    try:
        schema = json.loads(fetch(url).decode("utf-8"))
    except (ValidationError, json.JSONDecodeError, UnicodeDecodeError) as error:
        problems.append(f"{manifest_type}: could not load schema {url}: {error}")
        return
    validator_type = jsonschema.validators.validator_for(schema)
    validator = validator_type(schema)
    errors = sorted(validator.iter_errors(doc), key=lambda item: list(item.path))
    for error in errors:
        location = "/".join(str(part) for part in error.path) or "<root>"
        problems.append(f"{manifest_type}: schema error at {location}: {error.message}")


def check_schema_header(path: Path, manifest_type: str, problems: list[str]) -> None:
    first_line = path.read_text(encoding="utf-8").splitlines()[0] if path.stat().st_size else ""
    expected = (
        "# yaml-language-server: $schema="
        + SCHEMA_URL_TEMPLATE.format(
            manifest_type=manifest_type, schema_version=SCHEMA_VERSION
        )
    )
    if first_line.strip() != expected:
        problems.append(
            f"{path.name}: first line must be the schema header:\n    {expected}\n"
            f"  found: {first_line!r}"
        )


def check_no_placeholders(path: Path, problems: list[str]) -> None:
    text = path.read_text(encoding="utf-8")
    if PLACEHOLDER_PATTERN.search(text):
        problems.append(f"{path.name}: unreplaced template placeholder {PLACEHOLDER_PATTERN.search(text).group(0)}")


def nested_installer_files(doc: dict, installer: dict) -> list:
    files = installer.get("NestedInstallerFiles")
    if files is None:
        files = doc.get("NestedInstallerFiles")
    return files or []


def nested_installer_type(doc: dict, installer: dict) -> str | None:
    return installer.get("NestedInstallerType") or doc.get("NestedInstallerType")


def check_installers(doc: dict, version: str, problems: list[str]) -> list[dict]:
    installers = doc.get("Installers") or []
    if not isinstance(installers, list) or len(installers) != 2:
        problems.append(f"installer: expected exactly two Installers entries, found {len(installers) if isinstance(installers, list) else 'none'}")
        return []
    expected_arch = {"x64": "x86_64", "arm64": "aarch64"}
    found_arch = {installer.get("Architecture") for installer in installers}
    if found_arch != set(expected_arch):
        problems.append(f"installer: expected architectures {sorted(expected_arch)}, found {sorted(found_arch)}")
    for installer in installers:
        architecture = installer.get("Architecture")
        download_arch = expected_arch.get(architecture)
        if not download_arch:
            continue
        expected_url = (
            "https://github.com/igor-couto/kill-port/releases/download/"
            f"v{version}/killport-{version}-windows-{download_arch}.zip"
        )
        if installer.get("InstallerUrl") != expected_url:
            problems.append(
                f"installer[{architecture}]: InstallerUrl must be {expected_url}, "
                f"found {installer.get('InstallerUrl')!r}"
            )
        if not isinstance(installer.get("InstallerSha256"), str) or not HEX64.match(
            installer["InstallerSha256"]
        ):
            problems.append(
                f"installer[{architecture}]: InstallerSha256 must be 64 lowercase hex "
                f"characters, found {installer.get('InstallerSha256')!r}"
            )
        if nested_installer_type(doc, installer) != "portable":
            problems.append(f"installer[{architecture}]: effective NestedInstallerType must be 'portable'")
        files = nested_installer_files(doc, installer)
        matching = [
            entry
            for entry in files
            if isinstance(entry, dict) and entry.get("RelativeFilePath") == "killport.exe"
        ]
        if not matching:
            problems.append(f"installer[{architecture}]: NestedInstallerFiles must contain killport.exe")
        elif matching[0].get("PortableCommandAlias") != "killport":
            problems.append(f"installer[{architecture}]: PortableCommandAlias must be 'killport'")
    return installers


def check_locale(doc: dict, problems: list[str]) -> None:
    required_strings = [
        "PackageName",
        "Publisher",
        "License",
        "ShortDescription",
        "Moniker",
        "PackageUrl",
        "PublisherUrl",
        "PublisherSupportUrl",
        "LicenseUrl",
        "ReleaseNotesUrl",
    ]
    for field in required_strings:
        value = doc.get(field)
        if not isinstance(value, str) or not value.strip():
            problems.append(f"defaultLocale: {field} must be a non-empty string")
    short_description = doc.get("ShortDescription") or ""
    if not 3 <= len(short_description.strip()) <= 256:
        problems.append("defaultLocale: ShortDescription must be 3-256 characters")
    tags = doc.get("Tags") or []
    if not isinstance(tags, list) or len(tags) > 16:
        problems.append("defaultLocale: Tags must be a list of at most 16 entries")
    else:
        for tag in tags:
            if not isinstance(tag, str) or not TAG_PATTERN.match(tag):
                problems.append(f"defaultLocale: tag {tag!r} must be lowercase with hyphens")


    for field in ("PackageUrl", "PublisherUrl", "PublisherSupportUrl", "LicenseUrl", "ReleaseNotesUrl"):
        value = doc.get(field)
        if isinstance(value, str) and not URL_PATTERN.match(value):
            problems.append(f"defaultLocale: {field} must be an https URL, found {value!r}")


def check_hashes(installers: list[dict], x64_zip: Path | None, arm64_zip: Path | None, problems: list[str]) -> None:
    assets = {"x64": x64_zip, "arm64": arm64_zip}
    for installer in installers:
        asset = assets.get(installer.get("Architecture"))
        if asset is None:
            continue
        if not asset.is_file():
            problems.append(f"downloaded asset for {installer.get('Architecture')} not found: {asset}")
            continue
        digest = hashlib.sha256(asset.read_bytes()).hexdigest()
        if digest.lower() != str(installer.get("InstallerSha256", "")).lower():
            problems.append(
                f"installer[{installer.get('Architecture')}]: InstallerSha256 {installer.get('InstallerSha256')} "
                f"does not match SHA256 of {asset.name} ({digest})"
            )


def check_directory_layout(manifest_dir: Path, identifier: str, version: str, problems: list[str]) -> None:
    segments = identifier.split(".")
    expected_tail = [segments[0][0].lower(), *segments, version]
    actual_tail = list(manifest_dir.resolve().parts)[-len(expected_tail) :]
    if actual_tail != expected_tail:
        problems.append(
            "manifest directory must end with "
            + "/".join(expected_tail)
            + f", found .../{'/'.join(actual_tail)}"
        )


def check_urls(docs: dict, installers: list[dict], problems: list[str]) -> None:
    urls: list[tuple[str, str]] = []
    for index, installer in enumerate(installers):
        if isinstance(installer.get("InstallerUrl"), str):
            urls.append((f"installer[{index}].InstallerUrl", installer["InstallerUrl"]))
    for field in ("PackageUrl", "PublisherUrl", "PublisherSupportUrl", "LicenseUrl", "ReleaseNotesUrl"):
        value = docs["defaultLocale"].get(field)
        if isinstance(value, str):
            urls.append((f"defaultLocale.{field}", value))
    for label, url in urls:
        try:
            status = url_status(url)
        except ValidationError as error:
            problems.append(f"{label}: {error}")
            continue
        if status >= 400:
            problems.append(f"{label}: {url} returned HTTP {status}")


def validate(args: argparse.Namespace) -> list[str]:
    manifest_dir = Path(args.manifest_dir)
    if not manifest_dir.is_dir():
        raise ValidationError(f"manifest directory not found: {manifest_dir}")
    problems: list[str] = []
    docs: dict[str, dict] = {}
    paths: dict[str, Path] = {}
    for manifest_type, file_name in EXPECTED_FILES.items():
        path = manifest_dir / file_name
        paths[manifest_type] = path
        if not path.is_file():
            problems.append(f"missing manifest file: {path}")
            continue
        check_schema_header(path, manifest_type, problems)
        check_no_placeholders(path, problems)
        try:
            doc = load_yaml(path)
        except Exception as error:  # noqa: BLE001 - report any YAML parser failure
            problems.append(f"{path.name}: invalid YAML: {error}")
            continue
        if not isinstance(doc, dict):
            problems.append(f"{path.name}: manifest must be a YAML mapping")
            continue
        docs[manifest_type] = doc
        check_schema(doc, manifest_type, problems)

    if len(docs) != len(EXPECTED_FILES):
        return problems

    if docs["version"].get("ManifestType") != "version":
        problems.append("version: ManifestType must be 'version'")
    if docs["installer"].get("ManifestType") != "installer":
        problems.append("installer: ManifestType must be 'installer'")
    if docs["defaultLocale"].get("ManifestType") != "defaultLocale":
        problems.append("defaultLocale: ManifestType must be 'defaultLocale'")
    for manifest_type, doc in docs.items():
        if doc.get("ManifestVersion") != SCHEMA_VERSION:
            problems.append(f"{manifest_type}: ManifestVersion must be {SCHEMA_VERSION}")
        if doc.get("PackageIdentifier") != EXPECTED_PACKAGE_IDENTIFIER:
            problems.append(f"{manifest_type}: PackageIdentifier must be {EXPECTED_PACKAGE_IDENTIFIER}")

    version = str(docs["version"].get("PackageVersion", ""))
    if not version:
        problems.append("version: PackageVersion must not be empty")
        return problems
    for manifest_type, doc in docs.items():
        if doc.get("PackageVersion") != version:
            problems.append(f"{manifest_type}: PackageVersion must be {version!r}")
    if docs["version"].get("DefaultLocale") != docs["defaultLocale"].get("PackageLocale"):
        problems.append("version.DefaultLocale must match defaultLocale.PackageLocale")
    if docs["defaultLocale"].get("PackageLocale") != EXPECTED_LOCALE:
        problems.append(f"defaultLocale: PackageLocale must be {EXPECTED_LOCALE}")
    if docs["defaultLocale"].get("PackageName") != "killport":
        problems.append("defaultLocale: PackageName must be 'killport'")
    if docs["defaultLocale"].get("Publisher") != "Igor Couto":
        problems.append("defaultLocale: Publisher must be 'Igor Couto'")
    if docs["defaultLocale"].get("License") != "MIT":
        problems.append("defaultLocale: License must be 'MIT'")
    if docs["defaultLocale"].get("Moniker") != "killport":
        problems.append("defaultLocale: Moniker must be 'killport'")

    installers = check_installers(docs["installer"], version, problems)
    check_locale(docs["defaultLocale"], problems)
    check_directory_layout(manifest_dir, EXPECTED_PACKAGE_IDENTIFIER, version, problems)
    x64_zip = Path(args.x64_zip) if args.x64_zip else None
    arm64_zip = Path(args.arm64_zip) if args.arm64_zip else None
    if x64_zip or arm64_zip:
        check_hashes(installers, x64_zip, arm64_zip, problems)
    if args.skip_url_checks:
        print("SKIP: URL reachability checks disabled (--skip-url-checks)")
    else:
        check_urls(docs, installers, problems)
    return problems


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--manifest-dir", required=True, help="directory containing the three rendered manifest files")
    parser.add_argument("--x64-zip", help="downloaded killport-<version>-windows-x86_64.zip asset")
    parser.add_argument("--arm64-zip", help="downloaded killport-<version>-windows-aarch64.zip asset")
    parser.add_argument("--skip-url-checks", action="store_true", help="skip HTTPS reachability checks for manifest URLs")
    args = parser.parse_args()

    print(f"Validating WinGet manifests in {Path(args.manifest_dir).resolve()}")
    try:
        problems = validate(args)
    except ValidationError as error:
        print(f"FAIL: {error}", file=sys.stderr)
        return 1
    if problems:
        print(f"FAIL: {len(problems)} manifest problem(s) found:", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        return 1
    print("OK: rendered WinGet manifests conform to the winget-pkgs 1.28 schema and killport layout")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
