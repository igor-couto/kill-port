# Chocolatey packaging for killport

Package sources for the [`killport`](https://github.com/igor-couto/kill-port)
[Chocolatey Community Repository](https://community.chocolatey.org/packages)
package, plus the reusable GitHub Actions workflow that builds, validates and
pushes each release.

The package does **not** embed or redistribute `killport.exe`. It is a small
download package: `tools/chocolateyInstall.ps1` downloads the official Windows
ZIP for the machine architecture from the GitHub release, verifies its SHA256
and adds a `killport` shim to the PATH. This avoids the requirement to include a
`LICENSE.txt`/`VERIFICATION.txt` for redistributed binaries and keeps the
package tiny.

* Package id: `killport`
* Package version: the release version, without the leading `v` (for example
  release `v0.1.0` becomes package `0.1.0`)
* Supported architectures: Windows x64 (`AMD64`) and Windows ARM64; there is no
  32-bit x86 build, so the install script fails with a clear message on true
  32-bit Windows.

## Layout

| Path | Purpose |
| --- | --- |
| `packaging/chocolatey/killport.nuspec` | Package metadata template. Version and release notes URL are injected at build time. |
| `packaging/chocolatey/tools/chocolateyInstall.ps1` | Architecture-aware download with SHA256 verification, unzip into `$toolsDir`, `Install-BinFile` shim. |
| `packaging/chocolatey/tools/chocolateyUninstall.ps1` | Removes the shim with `Uninstall-BinFile` (CPMR0036). |
| `packaging/chocolatey/tests/Test-InstallScript.ps1` | Unit harness with stubbed Chocolatey helpers; proves architecture selection, checksums, unzip destination and shim handling. |
| `packaging/chocolatey/tests/Test-Package.ps1` | End-to-end local validation: downloads the release assets, renders templates, parses scripts, runs the harness, runs `choco pack` and inspects the `.nupkg`. |
| `.github/workflows/publish-chocolatey.yml` | Reusable workflow: release download, SHA256, render, pack, dry-run install test, push, job summary. |

## How the package works

Installing the package:

1. Detects the native architecture. `PROCESSOR_ARCHITEW6432` is preferred over
   `PROCESSOR_ARCHITECTURE` because Chocolatey can run install scripts from a
   32-bit host process on 64-bit Windows (the Community Repository verifier
   deliberately does this with its forcex86 install). On Windows ARM64 an
   x64-emulated host process reports `AMD64` + `PROCESSOR_ARCHITEW6432=ARM64`,
   which is also handled.
2. Downloads `killport-<version>-windows-x86_64.zip` or
   `killport-<version>-windows-aarch64.zip` from
   `https://github.com/igor-couto/kill-port/releases/download/v<version>/`
   with `Get-ChocolateyWebFile -Checksum ... -ChecksumType 'sha256'`.
3. Extracts it into the package's `tools` directory with
   `Get-ChocolateyUnzip` (the ZIP contains `killport.exe` and `LICENSE`).
4. Adds `killport` to the PATH with `Install-BinFile`
   (`$env:ChocolateyInstall\bin\killport.exe`).

Uninstalling removes the shim with `Uninstall-BinFile`; Chocolatey removes the
rest of the package directory (`killport.exe`, the downloaded ZIP, the scripts).

Upgrading: Chocolatey uninstalls the old version and installs the new one.
There is no `chocolateyBeforeModify.ps1` because the package keeps no state
outside its own package directory and the Chocolatey bin directory; the old
package's uninstall script removes the shim before the new version installs it,
so no extra hook is needed. (`chocolateyBeforeModify.ps1` is required only when
the old version's files must be removed or changed *before* the new version
installs; that does not apply here.)

### Templated values

The files in this directory are templates, not a ready-to-push package. The
workflow (and `Test-Package.ps1`) replace three tokens before `choco pack` runs:

| Token | Rendered value |
| --- | --- |
| `__VERSION__` | Release version without the leading `v` (`0.1.0`) |
| `__CHECKSUM_X64__` | SHA256 of `killport-<version>-windows-x86_64.zip` |
| `__CHECKSUM_ARM64__` | SHA256 of `killport-<version>-windows-aarch64.zip` |

The explicit `__TOKEN__` style is used instead of the NuGet `$version$`
property on purpose: the version appears in URLs and file names inside the
install script too, so a single render pass keeps everything visibly in sync
and lets the workflow fail closed if a token remains (CPMR0019 *Nuspec Contains
Templated Values* is a validator requirement). The workflow still passes
`choco pack --version` as belt and braces; `choco pack --version` overrides the
nuspec version (verified locally with Chocolatey 2.7.0).

**Never push a package built from the unrendered templates.** Use the workflow
or `Test-Package.ps1`, which render into a temporary build directory.

## One-time setup

1. **Create a Chocolatey Community Repository account.** Register at
   <https://community.chocolatey.org/account> (confirm the email and sign in).
   Review the [community packages disclaimer](https://docs.chocolatey.org/en-us/community-repository/community-packages-disclaimer/)
   once.
2. **Copy the API key.** Sign in and open <https://community.chocolatey.org/account>;
   copy the API key shown there. This is the value for `choco push`. See the
   [`choco apikey` documentation](https://docs.chocolatey.org/en-us/create/commands/api-key/).
3. **Add the GitHub repository secret `CHOCO_API_KEY`.** Repository settings ->
   *Secrets and variables* -> *Actions* -> *New repository secret*, name
   `CHOCO_API_KEY`, value the API key from step 2.
   The workflows do not use a GitHub *environment*, so no environment-level
   secret is needed. For local pushes you would instead run
   `choco apikey add -k '<key>' -s https://push.chocolatey.org/`; never commit
   the key to the repository.
4. **Optional: verify the setup with a dry run.**
   `gh workflow run publish-chocolatey.yml -f version=0.1.0 -f dry_run=true`.
   A dry run needs no secret: it builds the package and installs, runs
   `killport --version` and uninstalls it on the runner, but never pushes.

The publish job needs no `GH_TOKEN` secret: it uses the workflow's
`GITHUB_TOKEN` with `permissions: contents: read` to read the release assets.

## Publishing

### Automatic (per release)

`release.yml` is expected to call this workflow after the GitHub Release has
been created and populated:

```yaml
  publish-chocolatey:
    name: Publish Chocolatey
    needs: release
    permissions:
      contents: read
    uses: ./.github/workflows/publish-chocolatey.yml
    with:
      dry_run: false
    secrets: inherit
```

The workflow resolves the version from the release event (or the `version`
input for `workflow_call`), downloads the Windows ZIPs, computes their SHA256,
renders the templates, runs `choco pack`, then pushes to
`https://push.chocolatey.org/` with `CHOCO_API_KEY`.

If `CHOCO_API_KEY` is not configured, a publish run does **not** fail: it builds
and validates the package, skips the push with a prominent
`SKIPPED: CHOCO_API_KEY secret not configured` job summary warning, and
succeeds. That keeps release runs green for repositories that have not set up
Chocolatey yet. A push that is attempted and fails for any other reason fails
the job.

### Manual: dry run

```console
gh workflow run publish-chocolatey.yml -f version=0.1.0 -f dry_run=true
gh run watch
```

`dry_run` defaults to `true` for `workflow_dispatch`; an empty `version`
resolves the latest non-draft release with `gh release view --json tagName`.

### Manual: backfill the already published v0.1.0

The published `v0.1.0` tag predates `packaging/chocolatey`, so the `release`
event path cannot be used for it (the templates do not exist at that tag; the
workflow fails with a clear message). Run from the default branch instead:

```console
gh workflow run publish-chocolatey.yml -f version=0.1.0 -f dry_run=false
gh run watch
```

The workflow checks out the default branch, so it sees the final templates. It
then pushes `killport 0.1.0`; the pre-check and duplicate handling described
below make re-running safe.

### Idempotency

Before pushing, the workflow queries the community feed OData endpoint
(`FindPackagesById()?id='killport'`, paging through results) and skips the push
with a warning if the exact version already exists, including versions that are
unlisted. A version that was pushed but has not been approved yet is not
visible in the feed, so a second push of the same version is rejected by the
server; the workflow recognises that duplicate/conflict response and treats it
as a skip instead of a failure. A 403/Forbidden reply is treated as a real
failure (the id is owned by another maintainer, or the API key is wrong).

Anything the workflow needs from a release must already be published: it reads
assets with `gh release download`. A failed push can simply be re-run after the
cause is fixed.

## Moderation: checks, lead time, outcomes

The community repository is a **moderated** feed; every version (including
every update) is reviewed by a human before it is approved and installable. See
the [Moderation](https://docs.chocolatey.org/en-us/community-repository/moderation/)
documentation.

Automated checks run first, about 30 minutes after the push:

* **Validator** - quality rules (`Requirement`/`Guideline`/`Suggestion`/`Note`)
  from the [Package Validator Rules](https://docs.chocolatey.org/en-us/community-repository/moderation/package-validator/rules/).
  This package is designed to avoid the requirements: checksummed download,
  correct script names, `Install-BinFile` + `Uninstall-BinFile`, no embedded
  binaries, full nuspec metadata, space-separated tags, UTF-8 nuspec, no email
  address, no template leftovers, no deprecated helpers, no `Start-Process`,
  no custom downloaders.
* **Verifier** - actually installs/uninstalls the package on a clean Windows
  Server 2019 machine (including a 32-bit "forcex86" run on the 64-bit host) and
  checks that it works silently. See
  [Package Verifier](https://docs.chocolatey.org/en-us/community-repository/moderation/package-verifier/).
* **Package Scanner** - uploads the package and the downloaded binaries to
  VirusTotal and sets a scan status; see the section below and
  [Package Scanner](https://docs.chocolatey.org/en-us/community-repository/moderation/package-scanner/).

After the automated checks, a package moves to "Ready" and waits for a
moderator. If a requirement is flagged the package is set to "Waiting"; fix it
and **resubmit the exact same version**. Guidelines and suggestions do not
block approval. A package left in "Waiting" with no maintainer response is
followed up after 20 days and auto-rejected 15 days later
([cleaner](https://docs.chocolatey.org/en-us/community-repository/moderation/package-cleaner/),
and the review process description in the moderation documentation).

**Realistic lead time:** there is no published SLA. The automated checks start
within about 30 minutes, but the human review queue for a *first-time* package
can take days to several weeks. The `choco push` output still says "if you
don't hear back from moderators within 1-3 business days, please reply", but
Chocolatey maintainers have acknowledged this message is unrealistic and that
"the moderation queue and process in full can be several weeks"
([choco#2298](https://github.com/chocolatey/choco/issues/2298)). Recent
community experience in 2026 has included multi-week waits for the first
approval. Plan accordingly: treat a release as publishable to `choco install`
users only after the package page shows the version as approved, and do not gate
other release steps on approval. Do not expect same-day publication.

## VirusTotal / antivirus risk for an unsigned process-killing executable

`killport` terminates processes, and the Windows binary is **not
code-signed**. That combination is exactly what anti-malware heuristics look
for, so expect possible false positives.

What happens on the repository ([Package Scanner](https://docs.chocolatey.org/en-us/community-repository/moderation/package-scanner/)):

* The scanner sends the `.nupkg` and the binaries it downloads (the `.zip` and
  the `.exe` inside it, for both the 32-bit and 64-bit install paths) to
  VirusTotal.
* Detection counts map to a scan status: **Note** 1-5 detections (approval can
  proceed), **Warning** 6-10 detections (needs moderator exemption; the version
  is published as `Exempted`, and the package description must explain the
  detections), **Error** 11+ detections (cannot be approved; the version is
  sent back / rejected).
* Files over 200 MB cannot be scanned.

Mitigations, in order of impact:

1. **Code-sign the Windows executable.** An Authenticode certificate (OV or EV,
   for example Azure Trusted Signing or a commercial CA) and signing
   `killport.exe` in `release.yml` before zipping it is the single most
   effective fix for heuristic detections and SmartScreen warnings. This must be
   done in the release pipeline, not in this package; it is a Lead/release.yml
   change that needs a certificate purchase.
2. **Report false positives to the vendors.** VirusTotal only aggregates
   results; report per-vendor via
   [VirusTotal false-positive contacts](https://docs.virustotal.com/docs/false-positive-contacts),
   then ask a moderator to select *Rerun virus scanner?* in the review
   comments.
3. **Explain the software** in the package description if a Warning flag
   happens (the description already says the tool terminates processes) and
   link vendor documentation.

The package is deliberately not unsigned binary redistributing: it downloads
the exact release asset over HTTPS and verifies the SHA256 published in the
package script, which is also what the scanner and moderators check.

## Unlist vs. delete

There is no self-service delete for a package version. Maintainers change
visibility by ticking/unticking *Listed* for an individual version in the
**Version History** section of the package page, as described in
[List / Unlist a Package](https://docs.chocolatey.org/en-us/community-repository/maintainers/list-unlist-a-chocolatey-package/).
Unlisting a version hides it from new installs while keeping it for existing
pins, and it can be re-listed later. Once a version is approved it cannot be
replaced by pushing the same version again: unlist the broken version if
needed and publish a fixed higher version. Rejected package versions can be
picked back up within a year.

Use unlisting only when a published version is genuinely broken (bad asset,
wrong checksum); prefer pushing a fix as the next version so users upgrading
are not left on the broken one.

## Local validation

All commands below run on Windows PowerShell 5.1. There is no administrator
requirement, except where noted.

```powershell
# Full validation for a published release: downloads the real assets,
# computes SHA256, renders templates, parses scripts, runs the stub harness,
# runs choco pack and inspects the resulting package (44 checks).
cd packaging/chocolatey/tests
.\Test-Package.ps1 -Version 0.1.0

# Install/uninstall script harness on its own (70 checks): proves x64, ARM64,
# forcex86 and x64-emulated-on-ARM64 URL/checksum selection, the unzip target
# and shim creation/removal without downloading anything.
.\Test-InstallScript.ps1 -Version 0.1.0 `
  -ChecksumX64 4C8BC7A57596FC7945D2B434990FB6BBE996BBE959F5342DA6E7670251FE2505 `
  -ChecksumArm64 4E5EEDC340D5CF2CB9A2A144666971EF678F81D111C3924CD5962B2EFBD525C0

# Workflow lint (actionlint v1.7.12 or newer)
actionlint ..\..\.github\workflows\publish-chocolatey.yml

# Inspect a built package manually
choco pack <build-dir>\killport.nuspec --output-directory <build-dir> --version 0.1.0
Copy-Item <build-dir>\killport.0.1.0.nupkg <build-dir>\killport.0.1.0.zip
Expand-Archive <build-dir>\killport.0.1.0.zip <build-dir>\inspect
```

The 2026-11-17 local run of `Test-Package.ps1 -Version 0.1.0` passed 44/44
checks (plus 70/70 harness checks) with:

* `killport-0.1.0-windows-x86_64.zip` SHA256 `4C8BC7A57596FC7945D2B434990FB6BBE996BBE959F5342DA6E7670251FE2505`
* `killport-0.1.0-windows-aarch64.zip` SHA256 `4E5EEDC340D5CF2CB9A2A144666971EF678F81D111C3924CD5962B2EFBD525C0`
* `.nupkg` containing exactly `killport.nuspec`, `tools/chocolateyInstall.ps1`,
  `tools/chocolateyUninstall.ps1` plus NuGet metadata (no binaries embedded)

**What cannot be validated locally.** This host is not elevated, so
`choco install killport` cannot run here; the real install/version-check/
uninstall cycle is covered by the workflow's dry-run mode on the elevated
`windows-latest` runner. The real push, the Community Repository's automated
validator/verifier/scanner and human moderation also only happen after a push,
so they are exercised in CI and on the Chocolatey site rather than locally.
Do not upload the release assets to VirusTotal by hand just to "check": that
creates public scan records before the package is submitted.

## Releasing the next version

1. Bump `version` in `Cargo.toml` (and `Cargo.lock` if needed), commit and push.
2. Push a tag `v<version>`, for example `v0.2.0`. `release.yml` builds the
   assets, publishes the GitHub release and then calls this workflow with the
   release tag; the package version is `<version>`.
3. Watch the workflow run. If the secret is missing, add `CHOCO_API_KEY` and
   re-run the job; the version pre-check makes the re-run safe.
4. Track moderation at <https://community.chocolatey.org/packages/killport> and
   answer reviewer comments. Re-submit the **same version** if a requirement is
   flagged.

If a release event fired before the credentials existed, backfill it with the
`workflow_dispatch` example above using that version.

## Troubleshooting

| Symptom | Cause / fix |
| --- | --- |
| Job summary says `SKIPPED: CHOCO_API_KEY secret not configured` | Expected until the secret exists. Add it and re-run. |
| `403 Forbidden` / `authority to push` | Wrong API key, or the `killport` id belongs to another maintainer. `choco search killport --exact` and the OData feed were empty on 2026-11-17, but re-check before the first push. |
| Push rejected as "already exists" but the package page has no version | The previous push is probably still in moderation (not visible in the feed yet). The workflow treats it as a skip; track the package page and review comments. |
| `Packaging templates are missing from this ref` | The release tag predates `packaging/chocolatey`. Use `workflow_dispatch` from the default branch (backfill instructions above). |
| Verifier fails | Reproduce the install locally on an elevated x64 machine with the local source: `choco install killport --version <version> --source <build-dir> -y --no-progress`; check the verifier log link on the package page. |
| Virus scan flagged (Warning/Error) | See the VirusTotal section: code-sign the exe, report false positives, re-run the scanner from the review comments. |
| Package page shows the version as `Exempted` instead of `Approved` | Moderator exempted it from scanning (usually after a Warning). Users see a risk warning; fix the root cause before the next version. |
| Package id unavailable | If `choco search killport --exact` or the OData feed returns the package, ownership is established by the first approved push; do not create a `.install`/`.portable` variant just to avoid the conflict. |

## References

* [Moderation (Community Repository)](https://docs.chocolatey.org/en-us/community-repository/moderation/)
* [Package Validator rules](https://docs.chocolatey.org/en-us/community-repository/moderation/package-validator/rules/)
* [Package Verifier](https://docs.chocolatey.org/en-us/community-repository/moderation/package-verifier/)
* [Package Scanner (VirusTotal)](https://docs.chocolatey.org/en-us/community-repository/moderation/package-scanner/)
* [Package Cleaner](https://docs.chocolatey.org/en-us/community-repository/moderation/package-cleaner/)
* [List / unlist a package](https://docs.chocolatey.org/en-us/community-repository/maintainers/list-unlist-a-chocolatey-package/)
* [`choco pack`](https://docs.chocolatey.org/en-us/create/commands/pack/)
* [`choco push`](https://docs.chocolatey.org/en-us/create/commands/push/)
* [`choco apikey` (API key setup)](https://docs.chocolatey.org/en-us/create/commands/api-key/)
* [`Get-ChocolateyWebFile`](https://docs.chocolatey.org/en-us/create/functions/get-chocolateywebfile/)
* [`Get-ChocolateyUnzip`](https://docs.chocolatey.org/en-us/create/functions/get-chocolateyunzip/)
* [`Install-BinFile`](https://docs.chocolatey.org/en-us/create/functions/install-binfile/)
* [`Uninstall-BinFile`](https://docs.chocolatey.org/en-us/create/functions/uninstall-binfile/)
* [Moderation time expectations: chocolatey/choco#2298](https://github.com/chocolatey/choco/issues/2298)
* [VirusTotal false-positive contacts](https://docs.virustotal.com/docs/false-positive-contacts)
* [Azure Trusted Signing (code-signing option)](https://learn.microsoft.com/en-us/azure/trusted-signing/overview)

## Notes and known gaps

* The script file names are `chocolateyInstall.ps1` and
  `chocolateyUninstall.ps1` (camel case) because CPMR0003 requires exactly
  `chocolateyInstall.ps1`; Windows file systems are case-insensitive, so paths
  in lower case resolve to the same files.
* There is no `iconUrl` yet. CPMR0033 only *suggests* an icon; if one is added
  it must be hosted on a CDN that the maintainer controls (for example a
  jsDelivr URL for an image in this repository)  -  raw `githubusercontent.com`
  URLs are forbidden by CPMR0076.
* No 32-bit x86 asset exists upstream; the package intentionally errors on
  true 32-bit Windows instead of installing an incompatible binary. The
  Community Repository verifier's 32-bit install check runs on 64-bit Windows,
  where the architecture detection correctly selects the x64 asset.
* ARM64 selection is covered by the local stub harness and by the package
  scanner/verifier running the install script; the CI dry-run install itself
  runs on an x64 runner.
* `packageSourceUrl`/`projectSourceUrl` point into this repository, so they only
  resolve after the packaging files are merged to `main`. Push only after the
  merge.
* The Chocolatey package signing/provenance story is the repository's
  VirusTotal scan plus the SHA256 checksums in the install script; Chocolatey
  packages are not Authenticode-signed.
