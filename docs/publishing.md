# Publishing killport

`killport` ships as self-contained binaries through GitHub Releases. On top of
that, every release is published to three package-manager ecosystems so users do
not have to download and extract archives by hand:

| Channel | Users install with | Destination | Automated by | One-time setup | Review |
| --- | --- | --- | --- | --- | --- |
| Chocolatey | `choco install killport` | [community.chocolatey.org](https://community.chocolatey.org/packages/killport) | `.github/workflows/publish-chocolatey.yml` | `CHOCO_API_KEY` secret | Human moderation of every version; plan for days to weeks |
| WinGet | `winget install IgorCouto.killport` | [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs) | `.github/workflows/publish-winget.yml` | `WINGET_TOKEN` secret | Automated validation (minutes to hours) plus moderator review; usually days for a new package |
| APT | `sudo apt install killport` | GitHub Pages site `https://igor-couto.github.io/kill-port/` | `.github/workflows/publish-apt.yml` | Enable Pages with source *GitHub Actions*; signing secrets already exist | None; live right after the deploy job |

The channel-specific packaging sources live next to this document:

- [`packaging/chocolatey`](../packaging/chocolatey/README.md)
- [`packaging/winget`](../packaging/winget/README.md)
- [`packaging/apt`](../packaging/apt/README.md)

## How a release is published

1. Version is bumped in `Cargo.toml` and a matching tag is pushed (`v0.2.0`).
2. `.github/workflows/release.yml` builds every target, packages the archives,
   builds the `.rpm`/`.deb` files with nfpm, generates `SHA256SUMS`, signs every
   asset with the repository GPG key, and creates the GitHub Release.
3. After the release exists, `release.yml` calls the three publish workflows as
   reusable workflows (`workflow_call`, `dry_run: false`).
4. Each publish workflow resolves the version, downloads the release assets it
   needs, re-derives the SHA256 checksums from those exact assets, validates the
   package it is about to publish, and only then talks to the registry.
5. Every publish workflow is idempotent: if the version is already published (or
   already queued in moderation), it is skipped with a warning in the job summary
   instead of failing. The APT repository is rebuilt from all published releases
   on every run, so it is also reproducible by simply re-running the workflow.

Publishing is deliberately decoupled from building: a registry outage, a missing
credential or a moderation rejection never makes the GitHub Release itself fail.
When a credential is missing, the affected publish job builds and validates what
it can, reports `SKIPPED` in the job summary, and succeeds.

> The GitHub Release is created with the repository `GITHUB_TOKEN`. GitHub does
> not start new workflow runs for events caused by that token, so the three
> workflows are invoked directly from `release.yml`; the `release: published`
> trigger exists for releases created manually in the GitHub UI.

### Manual backfill and dry runs

Each publish workflow can be started by hand from Actions → *Publish ...* →
*Run workflow*:

| Input | Meaning |
| --- | --- |
| `version` | Version to publish, e.g. `0.1.0` or `v0.1.0`. Empty means the latest GitHub Release. This is how `v0.1.0` is backfilled. |
| `dry_run` | Defaults to `true` for manual runs: build and validate exactly what would be published, but do not push/deploy anything. Set to `false` to actually publish. |

Backfill the already released `v0.1.0` after merging the packaging changes:

```console
gh workflow run publish-chocolatey.yml -f version=0.1.0 -f dry_run=false
gh workflow run publish-winget.yml     -f version=0.1.0 -f dry_run=false
gh workflow run publish-apt.yml        -f version=0.1.0 -f dry_run=false
```

Backfill **must** use `workflow_dispatch` (it runs from the default branch, which
contains the packaging files). The `release: published` trigger checks out the
release tag, and `v0.1.0` predates `packaging/`; the workflows detect that and
fail with an explicit backfill instruction rather than an obscure error.

### Continuous validation

`.github/workflows/packaging-validation.yml` runs all three publish workflows in
dry-run mode whenever packaging files or release workflows change. That catches
broken manifests, checksums and scripts on the pull request, without needing any
registry credentials.

## Credentials

Add the following as repository secrets under *Settings → Secrets and variables
→ Actions*. They are only needed for the channel you are ready to publish.

| Secret | Used by | How to obtain | Notes |
| --- | --- | --- | --- |
| `CHOCO_API_KEY` | Chocolatey | Create an account on [community.chocolatey.org](https://community.chocolatey.org/), then copy the API key from the account page | One key publishes all versions. Keep it secret; rotate if leaked. |
| `WINGET_TOKEN` | WinGet | GitHub → *Settings → Developer settings → Personal access tokens (classic)* → generate with the `public_repo` scope | `wingetcreate` does not support fine-grained tokens. The token owner becomes the fork/PR author, so a dedicated bot account is recommended. Set an expiry and rotate. |
| `GPG_PRIVATE_KEY` | APT (already present) | The repository signing key already used for release assets | The public halves are published as `killport.gpg` (binary keyring) and `killport.asc` (armored). |
| `GPG_PASSPHRASE` | APT (already present) | Passphrase of the signing key | Only copied to the signing step; never printed. |

The APT deployment additionally uses the workflow's `GITHUB_TOKEN` with
`pages: write` and `id-token: write`; `release.yml` grants those permissions to
the `publish-apt` job only.

## One-time setup per channel

### Chocolatey

1. Create the package owner account on [community.chocolatey.org](https://community.chocolatey.org/).
2. Copy the API key and save it as the `CHOCO_API_KEY` repository secret.
3. Run the publish workflow for `v0.1.0` (`dry_run=false`), then watch the
   [package page](https://community.chocolatey.org/packages/killport) for the
   moderation verdict. New packages and new versions are reviewed by a human
   moderator; there is no SLA, and waits ranging from a day to several weeks have
   been reported. Pushed versions cannot be deleted (only unlisted), so always
   dry-run first. Automated validator, install/uninstall verifier and VirusTotal
   scans run before the human review; an unsigned process-terminating executable
   can attract antivirus false positives (see
   [`packaging/chocolatey/README.md`](../packaging/chocolatey/README.md)).

### WinGet

1. Create a classic GitHub PAT with the `public_repo` scope (a dedicated bot
   account is recommended) and save it as `WINGET_TOKEN`.
2. Sign the Microsoft CLA once (the bot asks on the first PR).
3. Run the publish workflow for `v0.1.0`. `wingetcreate` forks
   `microsoft/winget-pkgs`, commits the manifest set and opens a PR from the
   token owner's account.
4. Watch the PR: the validation pipeline runs manifest, installer, hash and
   binary-security checks, then a moderator merges it. First-time packages get
   more scrutiny. A PR with no activity for five days is labelled
   `No-Recent-Activity` and is closed automatically after three more days.

Manifests target the schema the community repository currently asks for
(`ManifestVersion: 1.28.0`) and include the required
`# yaml-language-server: $schema=...` headers. The security pipeline rejects
anything flagged as a potentially unwanted application (PUA) regardless of
intent, so code signing matters here too.

### APT repository

1. One-time manual step (repository admin): **Settings → Pages → Build and
   deployment → Source: `GitHub Actions`**. A workflow running with
   `GITHUB_TOKEN` cannot create the Pages site.
2. If the `github-pages` environment created by Pages restricts deployments to
   `main`, add a tag policy for `v*` under **Settings → Environments →
   github-pages → Deployment branches and tags**. Tag-triggered releases fail in
   the deploy job without it.
3. Run the publish workflow once with `dry_run=false` — or let the next release
   do it. It builds the signed repository from the `.deb` assets of every
   published release, uploads it as a Pages artifact and deploys it.
4. Users add the signed repository once (see the README install section) and
   afterwards `apt update && apt install killport` just works.

There is no `gh-pages` branch: GitHub Releases are the version store. Every run
enumerates all published releases, downloads their `.deb` files, rebuilds the
repository and deploys it, so old versions stay installable and a re-run fully
reproduces the site.

Signing key strategy: the workflow reuses the existing release-signing key so
there is one key to protect. If you prefer a dedicated APT key, create
`APT_GPG_PRIVATE_KEY` / `APT_GPG_PASSPHRASE` secrets and point the workflow at
them before rotating — clients pin the key they installed, so publish the new
public key first.

The official Debian and Ubuntu archives are a different, much slower path; see
[`packaging/apt/README.md`](../packaging/apt/README.md) for the ITP/sponsorship
process and the Ubuntu PPA alternative.

## Verifying a publish

- Chocolatey: the job summary reports the push result and moderation next steps;
  afterwards `choco search killport --exact --all-versions` lists the version.
- WinGet: the job summary prints the PR URL; after merge,
  `winget show IgorCouto.killport` shows the published version.
- APT: the *Deploy to GitHub Pages* job summary prints the page URL;
  `curl -fsSL https://igor-couto.github.io/kill-port/dists/stable/InRelease` and
  `apt-get update` on a Debian/Ubuntu host confirm the signed repository. The
  repository `index.html` lists the versions currently served.

## Withdrawing a version

| Channel | Action |
| --- | --- |
| Chocolatey | Unlist the version from the package page (it stays installable by exact version but disappears from search). Deleting is not possible. |
| WinGet | Close the open PR before it merges. After a merge the manifest is immutable; publish a fixed version and, for security issues, contact the moderators in the PR. |
| APT | The site is rebuilt from GitHub Releases, so withdrawing means updating the affected release asset (or deleting the release) and re-running `publish-apt.yml`. Keep old releases listed if possible so pinned installs keep working. |

## Known risks

- **Unsigned binaries.** All binaries are currently unsigned. Windows SmartScreen
  may warn on `killport.exe`, and both the Chocolatey scanner (VirusTotal) and
  the WinGet binary-security validation are stricter for unsigned software — a
  CLI whose purpose is terminating processes can attract false positives. Code
  signing (Azure Trusted Signing, SignPath, or a commercial certificate) is the
  single most valuable follow-up.
- **Moderation lead times.** Chocolatey review is human and can lag releases by
  weeks; WinGet merges are usually much faster but still manual. Announce new
  versions only after they appear on the registry.
- **GitHub Pages quotas.** The site has a soft limit of 1 GB and about
  100 GB/month of bandwidth, which is ample for this tool. Published Pages
  artifacts also count against Actions storage. If it is ever outgrown, move
  `pool/` and `dists/` to object storage or a dedicated package-hosting service;
  the rest of the pipeline is unchanged.
- **Duplicate publishers.** If a release is published manually in the GitHub UI
  *and* a tag is pushed, two workflow runs can race. The idempotency guards and
  the per-channel `concurrency` groups make that safe, but the log may show one
  run skipping because the other already published.
