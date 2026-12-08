# WinGet packaging for killport

This directory contains the [Windows Package Manager](https://learn.microsoft.com/en-us/windows/package-manager/)
(WinGet) manifests for `killport`, plus the tooling used by the
[`Publish WinGet`](../../.github/workflows/publish-winget.yml) GitHub Actions
workflow to validate them and open a pull request against the
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs) community
repository.

Once the package is accepted, Windows users install killport with:

```powershell
winget install --id IgorCouto.killport -e
```

Package identifier: **`IgorCouto.killport`** (moniker: `killport`).

## Files

| File | Purpose |
| --- | --- |
| `IgorCouto.killport.yaml` | Version manifest (`ManifestType: version`). |
| `IgorCouto.killport.installer.yaml` | Installer manifest: `InstallerType: zip` + `NestedInstallerType: portable`, x64 and arm64 installers, `PortableCommandAlias: killport`. |
| `IgorCouto.killport.locale.en-US.yaml` | Default locale metadata (publisher, license, descriptions, tags, release-notes URL). |
| `validate_manifests.py` | CI fallback validator used only when the GitHub Actions runner has no WinGet client (JSON Schema + cross-file/layout/hash/URL checks). |
| `README.md` | This document. |

The three manifest files are templates. The workflow substitutes:

| Placeholder | Value |
| --- | --- |
| `__VERSION__` | Release version without the leading `v`, e.g. `0.1.0`. |
| `__SHA256_X64__` | SHA256 of `killport-<version>-windows-x86_64.zip` (lowercase hex). |
| `__SHA256_ARM64__` | SHA256 of `killport-<version>-windows-aarch64.zip` (lowercase hex). |

They render into the layout WinGet requires:
`manifests/i/IgorCouto/killport/<version>/IgorCouto.killport{,.installer,.locale.en-US}.yaml`.

### Why `zip` + nested `portable`?

The official release assets are `.zip` archives that contain `killport.exe` (and
`LICENSE`) at the archive root. WinGet's archive installer type with a nested
portable installer is the documented way to install a zip-distributed CLI and
expose it on `PATH` through `PortableCommandAlias` — an approach already used by
packages such as
[`BurntSushi.ripgrep.MSVC`](https://github.com/microsoft/winget-pkgs/tree/master/manifests/b/BurntSushi/ripgrep/MSVC).
Scripts are expressly disallowed as installers. See
[`doc/manifest/schema/1.28.0/installer.md`](https://github.com/microsoft/winget-pkgs/blob/master/doc/manifest/schema/1.28.0/installer.md)
and [repository policies](https://github.com/microsoft/winget-pkgs/blob/master/doc/Policies.md).

### Schema version

New submissions must use a supported manifest schema; winget-pkgs' current
authoring guidance and PR checklist target **`ManifestVersion: 1.28.0`**
(older versions such as 1.12.0 are flagged as deprecated by the validation
pipeline). All three files therefore declare `1.28.0` and start with the
`# yaml-language-server: $schema=...` header that the validation pipeline
requires. See
[`doc/Authoring.md`](https://github.com/microsoft/winget-pkgs/blob/master/doc/Authoring.md)
and the [first-time contributor checklist](https://github.com/microsoft/winget-pkgs/blob/master/doc/FirstContribution.md).

## One-time setup

1. **Pick the GitHub account that will own the submissions.** The token user's
   personal account is used by wingetcreate to fork `microsoft/winget-pkgs`, so
   the account must be allowed to fork that public repository. Use the
   `igor-couto` account (the killport publisher).

2. **Sign the Microsoft CLA (first submission only).** The first pull request to
   `microsoft/winget-pkgs` gets a `Needs-CLA` label until the
   [Microsoft Contributor License Agreement](https://cla.opensource.microsoft.com/microsoft/winget-pkgs)
   is signed by the account opening the PR. This is a one-time, per-account
   action; see the note in
   [`doc/Validation.md`](https://github.com/microsoft/winget-pkgs/blob/master/doc/Validation.md)
   (step 01).

3. **Create a classic GitHub personal access token.** wingetcreate *does not
   support fine-grained tokens*
   ([winget-create#595](https://github.com/microsoft/winget-create/issues/595)).
   Create a **Tokens (classic)** PAT with the **`public_repo`** scope.
   Optionally add `delete_repo` so wingetcreate can delete the fork it creates
   when a submission fails. See
   [`doc/token.md`](https://github.com/microsoft/winget-create/blob/main/doc/token.md).

4. **Store the token as the repository secret `WINGET_TOKEN`.**
   Settings → Secrets and variables → Actions → New repository secret
   (or an organization secret with access to this repository).
   The workflow reads it only through step `env:` blocks
   (`WINGET_TOKEN`, and `WINGET_CREATE_GITHUB_TOKEN` for wingetcreate), never on
   a command line, and redacts it from captured output. See
   [Using secrets in GitHub Actions](https://docs.github.com/en/actions/security-for-github-actions/security-guides/using-secrets-in-github-actions).

5. **Wire the workflow into releases.** `.github/workflows/release.yml` already
   calls this workflow after the GitHub Release is published, passing the tag
   and `WINGET_TOKEN`:

   ```yaml
   publish-winget:
     name: Publish to WinGet
     needs: release
     uses: ./.github/workflows/publish-winget.yml
     with:
       version: ${{ github.ref_name }}
       dry_run: false
     secrets: inherit
   ```

No other credentials are needed. Validation-only runs (see
`.github/workflows/packaging-validation.yml`) pass `dry_run: true` and work
without any secret.

### Reusable-workflow interface

```yaml
on:
  release:
    types: [published]
  workflow_dispatch:
    inputs:
      version:    # e.g. 0.1.0 or v0.1.0; empty = latest release
      dry_run:    # boolean, default true
  workflow_call:
    inputs:
      version:  # string, default ""
      dry_run:  # boolean, default false
    secrets:
      WINGET_TOKEN: # optional; required for a real submission
```

Version resolution order: explicit `version` input (leading `v` stripped) →
`release:published` tag → latest release via `gh release view --json tagName`.
`dry_run` is true only when the input literal is exactly `true`, so:
* `workflow_dispatch` defaults to a dry run; uncheck *dry run* to publish.
* `workflow_call` publishes by default; validation callers must pass
  `dry_run: true`.
* `release:published` runs always publish (no inputs are set).

If `WINGET_TOKEN` is empty when a publish run reaches the submission step, the
workflow **skips** the submission, writes a prominent
`SKIPPED: WINGET_TOKEN secret not configured` warning to the job summary, and
**succeeds** — a missing registry credential must never fail a release. If a
token *is* configured and wingetcreate fails, the job fails loudly.
`release:published` checks out the release tag, so the workflow fails early with
a clear message for tags that predate this directory; backfill those with
`workflow_dispatch` from the default branch (see below).

## Publishing flow

### Automatic (new releases)

1. Bump `Cargo.toml`, commit, tag `vX.Y.Z`, push the tag.
2. `release.yml` builds/signs the assets, publishes the GitHub Release, then
   calls `publish-winget.yml` with the tag and `dry_run: false`.
3. The called workflow downloads `killport-X.Y.Z-windows-{x86_64,aarch64}.zip`
   from the release, computes the SHA256 values, renders the three manifests,
   validates them, then:
   * skips with a warning if the version manifest already exists in
     `microsoft/winget-pkgs` (`master` branch, via
     `raw.githubusercontent.com`), or if an open PR already proposes the same
     version (checked through the GitHub search API);
   * otherwise downloads the pinned wingetcreate release (version and SHA256 are
     pinned in the workflow), verifies the SHA256, and runs
     `wingetcreate submit --prtitle "New package: IgorCouto.killport version X.Y.Z" --no-open <manifest-dir>`.
4. The job summary shows the version, mode, validation result, local
   install-test result and the pull-request URL.

wingetcreate accepts a **directory** containing the multi-file manifest set
(`Path to a manifest file or directory containing the manifests`, per its
`submit --help`), which is what the workflow passes. It creates the PR from a
fork of `microsoft/winget-pkgs` owned by the token user.

### Dry run

`workflow_dispatch` with *dry run* checked (the default), or a caller passing
`dry_run: true`:

* `winget validate --manifest` (when the runner has the WinGet client),
* otherwise the pinned Python fallback (`validate_manifests.py`),
* then an install/uninstall smoke test from the local manifests when a WinGet
  client is available, and no PR.

### Backfilling v0.1.0 (or any old version)

`v0.1.0` was published before this packaging existed and its tag does not
contain `packaging/winget/`, so **do not re-publish the release** to trigger the
workflow — the `release:published` run checks out the tag and fails the early
guard. Instead run the workflow manually **from the default branch**:

1. Actions → **Publish WinGet** → *Run workflow*.
2. Branch: `main`.
3. `version`: `0.1.0` (or `v0.1.0`).
4. `dry_run`: leave `true` for a validation-only run, then re-run with `false`
   to open the PR.

Equivalent with the GitHub CLI:

```powershell
# validation only
gh workflow run publish-winget.yml -f version=0.1.0 -f dry_run=true
# submit
gh workflow run publish-winget.yml -f version=0.1.0 -f dry_run=false
```

A `workflow_dispatch` run from `main` uses the current packaging files, so it
works for releases that predate them.

## Validation and moderation

After the PR is opened, a GitHub App runs the winget-pkgs validation pipeline
directly on the PR's *Checks* tab. The 10 steps are (see
[`doc/Validation.md`](https://github.com/microsoft/winget-pkgs/blob/master/doc/Validation.md)):

1. Pull request validation (one package version, manifest files only, no
   conflicts, CLA),
2. schema/manifest validation (types, required fields, supported
   `ManifestVersion`, `yaml-language-server` headers, directory/file naming),
3. URL validation (installer and metadata URLs reachable over HTTPS),
4. URL domain validation (installer from an official publisher source),
5. manifest policy validation (content policies),
6. catalog content verification (version-range/`DisplayVersion` overlaps,
   dependencies),
7. installers scan (SHA256 match, antivirus, PUA detection),
8. installation validation (unattended install as a standard user, executable
   discovery, Defender scan),
9. installer metadata validation (icons etc.),
10. validation completion summary.

When the pipeline passes, the `Validation-Completed` label is applied and a
community moderator reviews the new package. New packages get more scrutiny
than updates because the moderator has to establish package identity, installer
provenance and metadata accuracy. After moderator approval the PR is
automatically merged and the package appears in the WinGet source (usually
within about an hour).

**Lead time:** there is no SLA. Automated validation commonly finishes within
minutes to a couple of hours; moderator review of a new package is typically on
the order of one to a few business days and can be longer during backlogs.
Moderators work the oldest ready PRs first — you can watch the
[new-package review queue](https://github.com/microsoft/winget-pkgs/pulls?q=is%3Apr+is%3Aopen+label%3ANew-Package+label%3AValidation-Completed+sort%3Acreated-asc)
and respond to any `Needs-Author-Feedback` label. A moderator can re-trigger a
transient validation run with `@wingetbot run`.

## Local validation

These are the commands used to verify the 0.1.0 manifests (reproducible from a
checkout, on a machine with the WinGet client). Render the templates first:

```powershell
$version = '0.1.0'
$assetDir = Join-Path $env:TEMP "killport-$version"
New-Item -ItemType Directory -Force $assetDir | Out-Null
foreach ($arch in 'x86_64','aarch64') {
  $name = "killport-$version-windows-$arch.zip"
  curl.exe -fsSL -o (Join-Path $assetDir $name) "https://github.com/igor-couto/kill-port/releases/download/v$version/$name"
}
$manifestDir = Join-Path $env:TEMP "winget-build\manifests\i\IgorCouto\killport\$version"
New-Item -ItemType Directory -Force $manifestDir | Out-Null
$replacements = @{
  '__VERSION__'      = $version
  '__SHA256_X64__'   = (Get-FileHash -Algorithm SHA256 (Join-Path $assetDir "killport-$version-windows-x86_64.zip")).Hash.ToLower()
  '__SHA256_ARM64__' = (Get-FileHash -Algorithm SHA256 (Join-Path $assetDir "killport-$version-windows-aarch64.zip")).Hash.ToLower()
}
foreach ($file in 'IgorCouto.killport.yaml','IgorCouto.killport.installer.yaml','IgorCouto.killport.locale.en-US.yaml') {
  $text = Get-Content -Raw (Join-Path 'packaging/winget' $file)
  foreach ($key in $replacements.Keys) { $text = $text.Replace($key, $replacements[$key]) }
  Set-Content -NoNewline -Encoding ascii (Join-Path $manifestDir $file) $text
}
```

Then:

```powershell
winget validate --manifest $manifestDir
# Manifest validation succeeded.

winget show --manifest $manifestDir
# killport 0.1.0, Publisher Igor Couto, MIT, x64 zip/portable installer...

winget install --manifest $manifestDir --accept-package-agreements --accept-source-agreements --disable-interactivity
# Successfully verified installer hash / Extracting archive / Successfully installed

& "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\IgorCouto.killport__DefaultSource\killport.exe" --version
# killport 0.1.0

winget uninstall --manifest $manifestDir --disable-interactivity
# Successfully uninstalled
```

Notes from an actual non-elevated Windows test (winget 1.29.380):

* `winget settings --enable LocalManifestFiles` prints *"This command requires
  administrator privileges"*, but the following `winget install --manifest`
  still succeeds because local manifest files are enabled by default in current
  clients (and GitHub-hosted runners are elevated). The workflow treats the
  settings failure as non-fatal.
* A local-manifest install is registered as
  `ARP\User\X64\IgorCouto.killport__DefaultSource`, **not** as
  `IgorCouto.killport`, so `winget uninstall --id IgorCouto.killport` reports
  "No installed package found". Uninstall with `winget uninstall --manifest
  <manifestDir>`, which is the workflow's primary path. This is a local-manifest
  dev-install artifact: installs from the community source uninstall by id
  normally.
* On that machine no portable link was created under
  `%LOCALAPPDATA%\Microsoft\WinGet\Links` (WinGet added the package directory to
  `PATH` instead), so the workflow accepts either footprint and verifies that the
  package directory is gone after uninstall.

Without the WinGet client, the same manifests can be checked against the
official JSON schemas (used automatically by CI when `winget` is missing):

```powershell
python -m pip install pyyaml==6.0.3 jsonschema==4.26.0
python packaging/winget/validate_manifests.py --manifest-dir $manifestDir `
  --x64-zip (Join-Path $assetDir 'killport-0.1.0-windows-x86_64.zip') `
  --arm64-zip (Join-Path $assetDir 'killport-0.1.0-windows-aarch64.zip')
# OK: rendered WinGet manifests conform to the winget-pkgs 1.28 schema and killport layout
```

`winget validate --manifest`, `winget show --manifest` and
`winget uninstall --manifest` are documented in the WinGet CLI reference
([validate](https://learn.microsoft.com/en-us/windows/package-manager/winget/validate),
[install](https://learn.microsoft.com/en-us/windows/package-manager/winget/install),
[show](https://learn.microsoft.com/en-us/windows/package-manager/winget/show),
[uninstall](https://learn.microsoft.com/en-us/windows/package-manager/winget/uninstall)).

## CI validation approach

The workflow detects the WinGet client on `windows-latest`:

* **WinGet client present** (current `windows-2025` image): runs
  `winget validate --manifest <dir>` — the same check contributors are told to
  run — and, in dry-run mode, a real local-manifest `winget install` /
  `killport --version` / `winget uninstall` smoke test. WinGet is available on
  Windows Server 2025 as part of App Installer
  ([WinGet docs](https://learn.microsoft.com/en-us/windows/package-manager/winget/)).
* **Client missing** (older runner images or a stripped image): installs the
  pinned `pyyaml`/`jsonschema` versions and runs `validate_manifests.py`, which
  checks the rendered files against the official
  `https://aka.ms/winget-manifest.*.1.28.0.schema.json` schemas, cross-file
  consistency, the WinGet directory layout, installer SHA256s against the
  downloaded assets, and metadata URL reachability. The dry run still succeeds
  deterministically without the client.

Neither path replaces the winget-pkgs validation app, which remains the
authoritative check on the PR.

## Unsigned binary, SmartScreen and PUA risk

The release executables are currently **unsigned**. Consequences:

* Microsoft Defender SmartScreen reputation is partly based on Authenticode
  signing; an unsigned, low-reputation executable downloaded directly may show
  "Windows protected your PC" / "Unknown publisher" prompts
  ([SmartScreen documentation](https://learn.microsoft.com/en-us/windows/security/operating-system-security/virus-and-threat-protection/microsoft-defender-smartscreen/)).
  WinGet installs verify the SHA256 from the manifest and usually avoid the
  Mark-of-the-Web download prompt, but the binary is still unsigned.
* winget-pkgs runs **multiple antivirus/PUA scans** on every installer and on
  the installed files. A CLI whose purpose is terminating processes can attract
  heuristic/false-positive detections, and the repository policy is strict: a
  package flagged as PUA cannot be accepted regardless of intent. See
  ["Security Scans and Potentially Unwanted Applications (PUA)"](https://github.com/microsoft/winget-pkgs/blob/master/doc/Policies.md#security-scans-and-potentially-unwanted-applications-pua).

Mitigations, in order of impact:

1. **Code-sign the Windows binaries** (Authenticode). Microsoft's
   [Azure Trusted Signing](https://learn.microsoft.com/en-us/azure/trusted-signing/)
   or a free-for-open-source service such as
   [SignPath.io](https://signpath.io/) are common options; the certificate
   builds SmartScreen reputation over time and reduces AV false positives.
   Signing does not change the WinGet manifest (portable archives have no
   signature field), only the shipped `.exe`/`.zip` bytes and therefore their
   SHA256 values, which the workflow recomputes automatically.
2. Submit any false positive to the
   [Microsoft Security Intelligence file submission](https://www.microsoft.com/wdsi/filesubmission)
   and include the winget-pkgs PR link, then ask a moderator to re-run
   validation with `@wingetbot run`.
3. Keep releases small and reproducible (the existing `strip = true` release
   profile and GitHub-hosted builds already help).

## Identifier, naming and collisions

WinGet package identifiers are `Publisher.Package` (extra segments allowed),
case-sensitive, and must match the directory layout under `manifests/` exactly:
`manifests/i/IgorCouto/killport/<version>`. The identifier here is
`IgorCouto.killport`, with display publisher `Igor Couto`, package name
`killport` and moniker `killport`; `winget search killport` returned no results
before submission, so the identifier and moniker are free. The moniker must stay
unique: if another package claims `killport`, searching by the bare term becomes
ambiguous (the identifier and `--exact` still work).

Rules that matter for future changes ([Authoring.md](https://github.com/microsoft/winget-pkgs/blob/master/doc/Authoring.md),
[Policies.md](https://github.com/microsoft/winget-pkgs/blob/master/doc/Policies.md)):

* one package version per PR; manifest files only (no README/tooling changes in
  the same PR);
* installer URLs must be version-specific and from the publisher's official
  source (GitHub release assets are accepted for GitHub-hosted projects);
  avoid vanity/latest URLs and URL shorteners;
* do not put versions or architecture suffixes in the identifier; versions live
  in `PackageVersion`;
* renaming an identifier later means a new package submission plus removal of
  the old one — choose now and keep it stable;
* `ManifestVersion: 1.28.0` until a newer schema is required (the validation
  pipeline flags deprecated schemas with `Manifest-Version-Deprecated`).

## Updating for future versions

The workflow is version-agnostic: a new `vX.Y.Z` release with the same two
`killport-X.Y.Z-windows-*.zip` assets needs **no changes** to this directory.
`release.yml` calls the workflow with the new tag and the manifests are rendered
from the release's assets and hashes. If a release was created without the
release workflow, run the workflow manually with the new version (see
[Backfilling](#backfilling-v010-or-any-old-version)).

If the release asset naming or archive layout changes, update both the
installer manifest template and `validate_manifests.py`, and run the local
validation above. New versions of an already-approved package are
`Package-Update` PRs and are generally reviewed faster than the initial
submission.

## Troubleshooting

| Symptom | Cause / action |
| --- | --- |
| Job summary: `SKIPPED: WINGET_TOKEN secret not configured` | Add the classic PAT as the `WINGET_TOKEN` repository secret and re-run the workflow (dispatch from `main`). |
| `This tag predates the WinGet packaging` | Tag does not contain `packaging/winget/`; backfill with `workflow_dispatch` from `main`, or re-tag a commit that contains these files. |
| `Version X.Y.Z is already published` | The version directory exists in `microsoft/winget-pkgs`; nothing to do. |
| `An open pull request already proposes ...` | A PR for this version is pending moderation; follow it instead of opening another. |
| `winget validate` fails locally | Read the reported field/line; common causes are a deprecated `ManifestVersion`, a missing schema header, an uppercase/lowercase hash mismatch, or a stale download. |
| `wingetcreate submit failed ... Token was invalid` | The `WINGET_TOKEN` secret is missing/expired/not a classic token with `public_repo`; rotate it. |
| PR has `Needs-CLA` | Sign the Microsoft CLA with the account that opened the PR (one time). |
| PR has `Error-Hash-Mismatch` / `Validation-HTTP-Error` | The release asset changed or the URL is unreachable; re-check hashes and use version-specific URLs. |
| PR has a `Policy-*` label | A moderator must review; see the label on the PR. |
| Validation failed transiently | A moderator can re-run it with `@wingetbot run`; pushing a fix also re-triggers it. |

## References

* WinGet client documentation: <https://learn.microsoft.com/en-us/windows/package-manager/winget/>
* WinGet manifest specification (1.28.0): <https://github.com/microsoft/winget-pkgs/tree/master/doc/manifest/schema/1.28.0>
* Authoring manifests: <https://github.com/microsoft/winget-pkgs/blob/master/doc/Authoring.md>
* First-time contributor checklist: <https://github.com/microsoft/winget-pkgs/blob/master/doc/FirstContribution.md>
* Validation pipeline (10 steps): <https://github.com/microsoft/winget-pkgs/blob/master/doc/Validation.md>
* Moderation overview: <https://github.com/microsoft/winget-pkgs/blob/master/doc/Moderation.md>
* Repository policies (installer types, PUA, URL rules): <https://github.com/microsoft/winget-pkgs/blob/master/doc/Policies.md>
* Windows Sandbox manifest test script: <https://github.com/microsoft/winget-pkgs/blob/master/doc/tools/SandboxTest.md>
* wingetcreate (Windows Package Manager Manifest Creator): <https://github.com/microsoft/winget-create>
* wingetcreate token/PAT requirements: <https://github.com/microsoft/winget-create/blob/main/doc/token.md>
* wingetcreate submit command: <https://github.com/microsoft/winget-create/blob/main/doc/submit.md>
* Pinned wingetcreate release used by CI: <https://github.com/microsoft/winget-create/releases/tag/v1.28.1.0>
* Microsoft CLA for winget-pkgs: <https://cla.opensource.microsoft.com/microsoft/winget-pkgs>
* GitHub Actions reusable workflows: <https://docs.github.com/en/actions/using-workflows/reusing-workflows>
* GitHub Actions secrets: <https://docs.github.com/en/actions/security-for-github-actions/security-guides/using-secrets-in-github-actions>
* GitHub Actions runner images (windows-2025 software list): <https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md>
* Microsoft Defender SmartScreen: <https://learn.microsoft.com/en-us/windows/security/operating-system-security/virus-and-threat-protection/microsoft-defender-smartscreen/>
