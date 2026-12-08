# killport APT repository

A signed APT repository for [`killport`](https://github.com/igor-couto/kill-port),
built by `.github/workflows/publish-apt.yml` and deployed to GitHub Pages as a
Pages artifact: <https://igor-couto.github.io/kill-port/>.

Users can install and upgrade the package with:

```console
$ sudo apt update
$ sudo apt install killport
$ killport --version
killport 0.1.0
```

Everything in this directory is self-contained and reproducible: the `.deb`
assets of every published GitHub release are collected, copied into a Debian
pool, indexed with `apt-ftparchive`, signed with GnuPG, verified with a real apt
client, and then deployed to GitHub Pages with `actions/upload-pages-artifact` +
`actions/deploy-pages`.

> Status: the repository, the script and the workflow are in place. The only
> step that cannot be automated from a workflow is switching GitHub Pages on
> once (see [One-time manual setup](#one-time-manual-setup)).

## Contents

- [Architecture](#architecture)
- [Repository layout](#repository-layout)
- [One-time manual setup](#one-time-manual-setup)
- [Signing key strategy](#signing-key-strategy)
- [User install instructions](#user-install-instructions)
- [Publishing a version](#publishing-a-version)
- [Backfilling v0.1.0](#backfilling-v010)
- [Local build and test](#local-build-and-test)
- [Official Debian / Ubuntu archive](#official-debian--ubuntu-archive)
- [Ubuntu PPA alternative](#ubuntu-ppa-alternative)
- [GitHub Pages limits and alternatives](#github-pages-limits-and-alternatives)
- [Troubleshooting](#troubleshooting)
- [References](#references)

## Architecture

The channel is a plain static Debian repository. No server-side logic exists:
GitHub Pages serves the files, and apt does all the work by reading
`dists/stable/Release` and verifying its signature against a keyring the user
downloaded once.

GitHub Releases are the immutable version store, not a branch: every publish run
enumerates all published releases, rebuilds the repository from **all** their
`.deb` assets, and deploys the result. A run therefore needs no state from
previous runs, and a re-run or backfill reproduces exactly the same repository.

```text
GitHub Releases (version store)                .github/workflows/publish-apt.yml
┌──────────────────────────┐                   ┌────────────────────────────────┐
│ v0.1.0: *.{deb,tar.gz,…} │  gh release list  │ 1. import GPG_PRIVATE_KEY       │
│ v0.2.0: *.{deb,tar.gz,…} │ ────────────────▶ │ 2. download every *.deb asset   │
│ v0.3.0: *.{deb,tar.gz,…} │                   │ 3. build-repo.sh (sign + index) │
└──────────────────────────┘                   │ 4. verify with a real apt       │
                                               │ 5. upload-pages-artifact        │
                                               │ 6. deploy-pages (Pages API)     │
                                               └───────────────┬────────────────┘
                                                               │ artifact deploy
                                                  ┌────────────▼─────────────┐
                                                  │ GitHub Pages             │
                                                  │ (source: GitHub Actions) │
                                                  └────────────┬─────────────┘
                                                               │ HTTPS
                                              ┌────────────────▼────────────────┐
                                              │ apt client:                     │
                                              │ deb [...] https://… stable main │
                                              │ signed-by=/etc/apt/keyrings/…   │
                                              └─────────────────────────────────┘
```

Deploying the repository as a Pages **artifact** (instead of pushing a `gh-pages`
branch) is deliberate: GitHub documents that commits pushed by a workflow using
the `GITHUB_TOKEN` do not trigger a Pages build, so a branch push would not
update the site reliably. The `deploy-pages` action deploys through the Pages
API with `pages: write` + `id-token: write`, which is the supported way to
publish from a workflow, and it needs no long-lived token.

* `pool/main/k/killport/` keeps every published `.deb`, so old versions stay
  installable and `apt` can pin/downgrade.
* `dists/stable/main/binary-<arch>/Packages(.gz)` are the per-architecture
  indices. The `Filename:` field is always repository-relative.
* `dists/stable/Release` lists the indices with MD5/SHA1/SHA256/SHA512 and is
  signed twice: `Release.gpg` (armored detached signature) and `InRelease`
  (clearsigned). Both are produced on every run.
* `killport.gpg` (binary keyring) and `killport.asc` (armored) are the public
  signing key; `index.html` is the small human-facing page and `.nojekyll` is a
  harmless leftover for clients that treat the deployment like a branch.

`build-repo.sh` is idempotent: it never deletes the pool, regenerates the
indices from everything in the pool, and is safe to re-run for the same
version. It requires only `apt-utils`, `gnupg`, `gzip`, `coreutils` and
`dpkg`, all present on a stock Debian/Ubuntu system or runner.

## Repository layout

The workflow builds this tree in `_site/` and deploys it as one Pages artifact:

```text
_site/
├── index.html                                   # install instructions + versions
├── .nojekyll
├── killport.gpg                                 # binary OpenPGP keyring (apt-ready)
├── killport.asc                                 # ASCII-armored public key
├── pool/
│   └── main/k/killport/
│       ├── killport_0.1.0-1_amd64.deb
│       ├── killport_0.1.0-1_arm64.deb
│       ├── killport_0.1.0-1_riscv64.deb
│       └── …                                    # one file set per release
└── dists/
    └── stable/
        ├── InRelease                            # clearsigned Release
        ├── Release                              # metadata + index hashes
        ├── Release.gpg                          # armored detached signature
        └── main/
            ├── binary-amd64/
            │   ├── Packages
            │   └── Packages.gz
            ├── binary-arm64/
            │   ├── Packages
            │   └── Packages.gz
            └── binary-riscv64/
                ├── Packages
                └── Packages.gz
```

Architectures are discovered from the pool, so a future `.deb` for another
architecture (or an `Architecture: all` package, which is listed in every
architecture index) is picked up without changes.

## One-time manual setup

Someone with **admin** permissions must enable GitHub Pages once. A workflow
using the default `GITHUB_TOKEN` cannot create the Pages site, so this step
cannot be automated safely:

1. Merge this packaging to the default branch (the builder and workflow must be
   on the branch you will dispatch from).
2. On GitHub: **Settings → Pages → Build and deployment**.
3. **Source**: **GitHub Actions** (not "Deploy from a branch").
4. No branch or folder has to be selected; the workflow itself uploads and
   deploys the artifact.
5. Run the workflow once (Actions → *Publish APT Repository* → *Run workflow*,
   `dry_run: false`) or publish the next release.

The `github-pages` environment created when Pages is enabled allows only the
`main` branch by default. Add a tag policy for `v*` (*Settings → Environments →
github-pages → Deployment branches and tags*) so tag-triggered releases can
deploy; otherwise the deploy job fails with "Tag ... is not allowed to deploy to
github-pages". Optionally require approval for the environment as well.

### Credentials

| Name | Where | Purpose |
| --- | --- | --- |
| `GPG_PRIVATE_KEY` | repository secret (already configured) | signs `Release.gpg` / `InRelease` and is exported as the public keyring |
| `GPG_PASSPHRASE` | repository secret (already configured) | passphrase for that key; may be empty for an unprotected key |
| `GITHUB_TOKEN` | automatic | reads release assets (`contents: read`) and deploys (`pages: write`, `id-token: write`) |

No new secrets are required. If the signing secrets are missing, the workflow
still builds and verifies the repository with a throwaway key but **never
deploys** it, and says so in the job summary.

Workflow permissions (`contents: read`, `pages: write`, `id-token: write`) are
declared at the top of `publish-apt.yml`. When the workflow is called from
`release.yml`, the caller job must grant the same permissions, because a called
workflow can only narrow, never widen, its caller's permissions.

### Reusable-workflow call from `release.yml`

`release.yml` creates the release with `GITHUB_TOKEN`. GitHub intentionally does
not start new workflow runs for events caused by that token, so the
`release: published` trigger of this workflow will **not** fire for a release
created by `release.yml`. Add an explicit call to `release.yml` instead:

```yaml
  publish-apt:
    name: Publish APT repository
    needs: release                       # the job that publishes the release
    permissions:
      contents: read
      pages: write
      id-token: write
    uses: ./.github/workflows/publish-apt.yml
    with:
      version: ${{ github.ref_name }}    # or ${{ needs.release.outputs.version }}
    secrets: inherit                     # passes GPG_PRIVATE_KEY/GPG_PASSPHRASE
```

`workflow_dispatch` remains available for manual and backfill runs.

## Signing key strategy

The apt repository is signed with the same key that already signs release
assets (`GPG_PRIVATE_KEY` / `GPG_PASSPHRASE`). That means **one key is used for
two purposes**, which is the main trade-off:

* **Reusing the release key (chosen default)** - no new secret, no new key
  ceremony, the key is already configured in the repository settings, and the
  project has exactly one identity for users to verify. Downside: rotating or
  compromising one purpose affects both, and the apt keyring users pin becomes
  the same fingerprint that signs `.asc` assets.
* **A dedicated apt key (alternative)** - generate a separate key, add
  `APT_GPG_PRIVATE_KEY` / `APT_GPG_PASSPHRASE` secrets, pass them to the
  workflow's `GPG_PRIVATE_KEY`/`GPG_PASSPHRASE` mapping, and keep the release
  key for asset signatures. Cleaner separation and independent rotation, at the
  cost of one more secret set. The published keyring file is what users pin, so
  the swap is transparent as long as the site stays available.

Key handling details:

* The private key is imported with CRLF stripping
  (`printf '%s\n' "$GPG_PRIVATE_KEY" | tr -d '\r' | gpg --batch --import`)
  because keys exported on Windows carry CRLF armor lines.
* `build-repo.sh` signs with `--batch --pinentry-mode loopback` and takes the
  passphrase from `GPG_PASSPHRASE`; an unprotected key (empty passphrase) works
  because the option is then omitted.
* Both public forms are exported on every run: `killport.gpg` is the binary
  keyring apt consumes directly, `killport.asc` is the ASCII-armored copy for
  people who prefer `gpg --dearmor`. The workflow verifies that dearmoring the
  `.asc` reproduces the `.gpg` byte for byte.
* The key fingerprint is printed in the build summary and on `index.html`.

**Rotation**: generate the new key in a trusted environment, update both
secrets, then run the publish workflow for the current version (a
`workflow_dispatch` run with `dry_run: false` is enough: it rebuilds and
re-signs the whole repository, so there is no old/new key mix). Users then
re-run the key download and `apt update`. Announce the new fingerprint - `apt`
will fail closed with `NO_PUBKEY` until the keyring is refreshed, which is the
correct behaviour. Keep the old key usable for one overlap period if you can.

## User install instructions

Ubuntu 22.04+/Debian 12+ (the keyring directory exists by default; on older
releases `sudo mkdir -p /etc/apt/keyrings` first):

```sh
# 1. Repository signing key (binary keyring; no gpg needed)
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://igor-couto.github.io/kill-port/killport.gpg | \
  sudo tee /etc/apt/keyrings/killport.gpg > /dev/null
sudo chmod 0644 /etc/apt/keyrings/killport.gpg

# 2. Repository, trusted only for this key
echo "deb [signed-by=/etc/apt/keyrings/killport.gpg] https://igor-couto.github.io/kill-port stable main" | \
  sudo tee /etc/apt/sources.list.d/killport.list > /dev/null

# 3. Install
sudo apt update
sudo apt install killport
killport --version
```

Deb822 variant for `/etc/apt/sources.list.d/killport.sources`:

```text
Types: deb
URIs: https://igor-couto.github.io/kill-port
Suites: stable
Components: main
Signed-By: /etc/apt/keyrings/killport.gpg
```

If you would rather import the armored key, the published `killport.asc` is
equivalent:

```sh
curl -fsSL https://igor-couto.github.io/kill-port/killport.asc | \
  sudo gpg --dearmor -o /etc/apt/keyrings/killport.gpg
```

Do **not** put the key in `/etc/apt/trusted.gpg.d` or use `apt-key`: that would
trust the key for every repository and is exactly what `signed-by` avoids. See
the Debian wiki instructions for third-party repositories for the rationale and
for optional pinning.

## Publishing a version

The workflow (`.github/workflows/publish-apt.yml`) runs in three ways:

* **`release: published`** - for releases created outside the repository's
  `GITHUB_TOKEN` (for example by a human or a PAT). Prereleases are skipped.
* **`workflow_call`** - the reliable path from `release.yml`; see above.
* **`workflow_dispatch`** - manual publish or backfill from the default branch:
  * `version`: `0.1.0` or `v0.1.0`; empty means "latest release".
  * `dry_run`: defaults to `true`; the repository is built and apt-verified but
    not deployed. Set `false` to deploy.

Each run:

1. resolves the version from the release event, the input, or the latest
   release;
2. **rebuilds the complete repository from GitHub Releases**: it lists every
   published (non-draft, non-prerelease) release, downloads all `*.deb` assets
   (deduplicated by file name) and hands the complete set to
   `packaging/apt/build-repo.sh`;
3. signs the repository and regenerates the indices;
4. verifies the result like a user would: imports the published keyring into
   `/etc/apt/keyrings/killport.gpg`, adds a temporary `file://` source with
   `signed-by`, runs `apt-get update`, `apt-get install killport`, checks
   `killport --version`, then removes the package, source and keyring;
5. on a real run, uploads `_site` as the Pages artifact and deploys it with
   `actions/deploy-pages`, writing the install snippet and version list to the
   job summary.

Re-running for the same version is safe and stateless: the repository is
rebuilt from the releases and deployed again. Nothing is carried over from a
previous run, so there is no branch to get out of sync.

To drop an old version from the repository, delete its release (or turn it into
a draft/prerelease) and run the publish workflow again - the rebuild no longer
includes it.

### Backfilling v0.1.0

`v0.1.0` was released before this packaging existed, so the release tag does not
contain `packaging/apt/`. A `release: published` run for that tag would check
out the tag and fail. The workflow therefore refuses early with a clear message
("This tag predates the APT packaging") instead of failing opaquely.

Backfill from the default branch instead:

1. Merge this packaging to the default branch.
2. Actions → **Publish APT Repository** → **Run workflow**:
   * `version`: `0.1.0`
   * `dry_run`: `false`
3. The run checks out the default branch (builder present), rebuilds the
   repository from the `.deb` assets of all published releases (including
   `v0.1.0`), deploys it, and the GitHub Pages site starts serving it.

Do not re-publish the release tag just to trigger the workflow.

## Local build and test

`build-repo.sh` can be exercised without GitHub, using a throwaway key. The
same recipe is used to validate the repository in CI-like conditions:

```sh
# from the repository root, in a Debian/Ubuntu container or host
sudo apt-get install -y --no-install-recommends apt-utils gnupg gzip
export GNUPGHOME=$(mktemp -d) && chmod 700 "$GNUPGHOME"
gpg --batch --pinentry-mode loopback --passphrase '' \
  --quick-gen-key 'test key <test@example.invalid>' rsa4096 sign never

mkdir -p /tmp/debs /tmp/repo
cp killport_0.1.0-1_*.deb /tmp/debs/
GPG_PASSPHRASE='' packaging/apt/build-repo.sh \
  --repo-dir /tmp/repo --debs-dir /tmp/debs --version 0.1.0

# inspect
cat /tmp/repo/dists/stable/main/binary-amd64/Packages
cat /tmp/repo/dists/stable/Release
gpgv --keyring /tmp/repo/killport.gpg \
  /tmp/repo/dists/stable/Release.gpg /tmp/repo/dists/stable/Release

# consume it like a real client
sudo install -m 0644 /tmp/repo/killport.gpg /etc/apt/keyrings/killport.gpg
echo "deb [signed-by=/etc/apt/keyrings/killport.gpg] file:///tmp/repo stable main" |
  sudo tee /etc/apt/sources.list.d/killport.list > /dev/null
sudo apt-get update && sudo apt-get install -y killport
killport --version
```

`build-repo.sh --help` documents every option (`--suite`, `--component`,
`--origin`, `--base-url`, `--key-id`, ...). The script also fails if
`--version` does not match any supplied package, if no signing key is present,
or if a required tool is missing.

## Official Debian / Ubuntu archive

Hosting our own apt repository solves distribution now; getting `killport` into
the official archives is a separate, much slower process.

**Debian**

1. File an **Intent To Package** (ITP) against the `wnpp` pseudo-package with
   `reportbug wnpp` (or mail `submit@bugs.debian.org`), including the package
   name, version, upstream author, URL, license and a description. One bug per
   source package.
2. Prepare a Debian source package: `debian/control`, `debian/rules`,
   `debian/copyright` (machine-readable), `debian/changelog`, `debian/watch`,
   plus tests. `killport` has zero crate dependencies, so it can build with
   plain `debhelper` (`dh_auto_build`/`cargo`); projects with dependencies use
   `dh-cargo` and the Debian Rust team's review process. Then build with
   `sbuild`, run `lintian`, and check reproducibility with `reprotest`.
3. Get a **Debian Developer sponsor**: upload the source package to
   `mentors.debian.net` (`dput mentors ...changes`), then address review
   comments. A sponsor uploads it into Debian unstable.
4. After the upload, the package migrates to testing once it has been in
   unstable for the required age and passes checks. Realistic lead time for a
   first-time packager: **weeks to months**, and it depends on finding a
   sponsor. The reward is every Debian derivative, including Ubuntu, can pick
   it up.

**Ubuntu**

Ubuntu imports packages from Debian unstable automatically ("syncs") when the
Ubuntu package would carry no delta, so a newly accepted Debian package appears
in the next Ubuntu development release without extra Ubuntu-specific work.
Packages not in Debian need an Ubuntu-specific review and a sponsor through
`ubuntu-motu`; stable Ubuntu releases do not accept new packages at all except
through backports/SRU, so for a stable release the PPA or this repository is the
practical route.

## Ubuntu PPA alternative

A Personal Package Archive on Launchpad is much faster than the official
archive and is Ubuntu-only:

1. Create a Launchpad account, add your OpenPGP key to it, and create a PPA
   (for example `ppa:igor-couto/killport`).
2. Reuse the same `debian/` directory (source package), bump the changelog with
   an Ubuntu version such as `0.1.0-1~ppa1`, build the source package, then
   `dput ppa:igor-couto/killport killport_0.1.0-1~ppa1_source.changes`.
3. Launchpad builds the binaries for the supported Ubuntu series.
4. Users add it with
   `sudo add-apt-repository ppa:igor-couto/killport && sudo apt install killport`.

Effort: an afternoon for the first upload (account + key + packaging), minutes
per later upload; binaries appear within tens of minutes to hours. It does not
replace Debian inclusion, is Ubuntu-only, and Launchpad has its own quotas for
PPAs (space/bandwidth) - check the Launchpad PPA help before publishing large
binaries.

Neither path replaces the GitHub Pages repository shipped here; they are
alternatives for users who prefer a distribution-managed channel.

## GitHub Pages limits and alternatives

Current documented limits for GitHub Pages sites:

* published site size: **1 GB** (recommended repository limit 1 GB too);
* **100 GB/month** soft bandwidth;
* **10 builds per hour** soft limit - but this limit does not apply when the
  site is built and published by a custom GitHub Actions workflow, which is
  exactly how this repository is deployed;
* deployments time out after 10 minutes; rate limiting may return HTTP 429.

A 200 KB `.deb` per architecture makes the size limit far away for this project.
Bandwidth is the first soft limit if the repository becomes popular; GitHub may
ask you to reduce usage rather than hard-failing.

If it is outgrown, the repository is just static files with stable HTTPS URLs,
so it can be served from anywhere:

* **Cloudflare R2 / S3 + CDN** - cheap object storage plus a CDN, with your own
  domain; keep the same `pool/` and `dists/` layout and point `URIs:` at it.
* **PackageCloud / Cloudsmith / Gemfury** - hosted Debian repositories with
  signing and retention; they handle the metadata for you (and can ingest the
  same `.deb` releases).
* **Any static host** (Netlify, Cloudflare Pages, an existing web server): the
  output of `build-repo.sh` is self-contained.

When moving, keep the URL path stable or publish a redirect; apt clients cache
the configured `URIs`, and changing them requires users to edit their source
file. A custom domain (`apt.killport.example`) set up before any move keeps that
option open.

## Troubleshooting

| Symptom | Cause / fix |
| --- | --- |
| `The following signatures couldn't be verified ... NO_PUBKEY` | The keyring is missing, stale (after rotation) or the wrong key was downloaded. Re-run the key download and `apt update`. |
| `E: The repository ... does not have a Release file` | Pages is not enabled with the GitHub Actions source yet, the deployment has not run, or the URL is wrong. Check the site root and `dists/stable/Release` in a browser. |
| `Release file ... is not valid yet` / expired | Check the client clock; the repository sets `Date:` only, no `Valid-Until`. |
| `404` for a `.deb` | The `Filename:` in `Packages` is repo-relative; verify the pool file is in the deployed artifact (check the job summary package list). |
| Site does not update after a green run | Inspect the `deploy` job and the `github-pages` environment. If Pages is not enabled, the deploy step fails; enable it with Source "GitHub Actions" (once). |
| Workflow fails "packaging/apt/build-repo.sh is missing" | The run checked out an old release tag; backfill with `workflow_dispatch` from the default branch (see above). |
| "no .deb asset for the target version" | The release has no `killport_<version>-*_<arch>.deb` assets. Fix the release, then re-run the workflow. |
| Deploy reports "SKIPPED: signing secret not configured" | Add the `GPG_PRIVATE_KEY` / `GPG_PASSPHRASE` repository secrets and re-run. |
| `gpg: signing failed: Inappropriate ioctl for device` | The passphrase was not supplied in batch mode; `build-repo.sh` handles this via loopback pinentry, so check `GPG_PASSPHRASE` was passed to the step. |
| Deploy waits for approval | The `github-pages` environment has a protection rule; approve it or remove the rule. |

To inspect a published repository without installing anything, fetch
`dists/stable/InRelease` and verify it with `gpgv --keyring killport.gpg
InRelease`.

## References

Authoritative sources used to design and verify this channel:

* Debian repository format (layout, `Release`, `Packages`, signing):
  <https://wiki.debian.org/DebianRepository/Format>
* Debian instructions for third-party repositories (`signed-by`, keyring file
  locations, armored vs binary keys, pinning):
  <https://wiki.debian.org/DebianRepository/UseThirdParty>
* `apt-ftparchive(1)` - `packages`, `release`, Release field options:
  <https://manpages.debian.org/bookworm/apt-utils/apt-ftparchive.1.en.html>
* `sources.list(5)` - one-line and deb822 source formats:
  <https://manpages.debian.org/bookworm/apt/sources.list.5.en.html>
* GitHub Pages usage limits (1 GB site, 100 GB/month bandwidth, 10 builds/hour
  and the custom-workflow exemption):
  <https://docs.github.com/en/pages/getting-started-with-github-pages/github-pages-limits>
* GitHub Pages publishing sources, including the note that commits pushed by a
  workflow using `GITHUB_TOKEN` do not trigger a Pages build (the reason this
  channel deploys an artifact instead of pushing a branch), and that
  configuring a source needs admin/maintainer permissions:
  <https://docs.github.com/en/pages/getting-started-with-github-pages/configuring-a-publishing-source-for-your-github-pages-site>
* GitHub Pages with a custom Actions workflow (`upload-pages-artifact` +
  `deploy-pages`):
  <https://docs.github.com/en/pages/getting-started-with-github-pages/using-custom-workflows-with-github-pages>
* `actions/upload-pages-artifact`:
  <https://github.com/actions/upload-pages-artifact>
* `actions/deploy-pages`:
  <https://github.com/actions/deploy-pages>
* `GITHUB_TOKEN` behaviour (events created with it do not start new runs):
  <https://docs.github.com/en/actions/security-for-github-actions/security-guides/automatic-token-authentication>
* Reusable workflows (`workflow_call`, secrets, permission inheritance):
  <https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows>
* Debian WNPP / ITP process:
  <https://www.debian.org/devel/wnpp/>
* Debian mentors and sponsorship:
  <https://mentors.debian.net/>
* Debian New Maintainers' Guide (source package, `debian/` directory):
  <https://www.debian.org/doc/manuals/maint-guide/>
* Debian Policy:
  <https://www.debian.org/doc/debian-policy/>
* `dh-cargo(1)` for Rust source packages:
  <https://manpages.debian.org/testing/dh-cargo/dh-cargo.1.en.html>
* Ubuntu: how packages are imported from Debian (syncs and merges):
  <https://ubuntu.com/project/docs/how-ubuntu-is-made/processes/merges-and-syncs/>
* Ubuntu PPA upload guide:
  <https://documentation.ubuntu.com/project/contributors/new-package/upload-packages-to-a-ppa/>
* Launchpad PPA help:
  <https://help.launchpad.net/Packaging/PPA>
