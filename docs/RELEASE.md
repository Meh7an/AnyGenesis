# Release procedure

GitHub Actions builds every download when a version tag is pushed and puts them on a draft
release; publishing it is a separate step by hand. Users get one file per platform: a Windows
installer (x64 and ARM64), a Linux AppImage and a macOS disk image; the toolchain, the
command-line anygenesis and the folder layout stay inside them.

| Workflow | Builds | On |
|----------|--------|----|
| `package-windows.yml` | `AnyGenesis-<version>-windows-x64-setup.exe`, `-windows-arm64-setup.exe` | `windows-latest`, `windows-11-arm` |
| `package-linux.yml` | `AnyGenesis-<version>-x86_64.AppImage` | `ubuntu-24.04` |
| `package-macos.yml` | `AnyGenesis-<version>-macos-arm64.dmg` | `macos-26` |
| `release.yml` | the draft release with all four and `SHA256SUMS` | a `v*` tag |

Each package workflow also runs on a pull request that touches the packaging, and by hand; it
then publishes nothing and leaves its files as the run's artifacts. Each tries its own package:
it builds games from synthetic ROMs with the packaged toolchain and runs them.

## 1. Prepare

1. Set the version in `[workspace.package]` of the root `Cargo.toml` (every crate takes it
   from there), then run any cargo command so `Cargo.lock` follows.
2. Update `docs/release-notes.md`, the text of the draft; `@VERSION@` becomes the version. One
   line per paragraph: GitHub shows every line break in release notes.
3. Run the gate: `cargo fmt --all --check`, `cargo xtask legal`,
   `cargo clippy --workspace --all-targets --locked -- -D warnings`,
   `cargo test --workspace --locked`.
4. Commit and push `main`.

## 2. Build

1. Optional, to check the signing first: `gh workflow run package-macos.yml --ref main -f
   signed=true`.
2. Tag `v<version>` and push the tag. The tag has to match the workspace version.
3. Approve the `macos-signing` deployment when the run asks for it.
4. The run ends with a draft release. A tag such as `v0.3.0-beta.1` makes a pre-release.

## 3. Check on clean machines

Download from the draft with a browser, so the system treats the files as downloaded.

- Windows: a fresh VM with nothing installed (Windows Sandbox refuses unsigned programs).
  Run the installer, start AnyGenesis from the Start menu, build and play Sonic 1 and
  Sonic 2, then uninstall.
- Windows ARM64: the same, in a fresh ARM64 VM.
- Linux: a clean distribution with no compiler. Make the AppImage executable, start it, build
  and play both games.
- macOS: a Mac, or a user account, with only the Command Line Tools. Open the disk image, drag
  AnyGenesis to Applications, double-click it, build and play both games.

## 4. Publish

Publish the draft on GitHub. Never put ROMs, ROM-derived files, built games, caches or dumps
on a release.

## Building a package locally

1. `cargo xtask toolchain <zig archive>` builds anygenesis, anygenesis-gui and the player
   library into `target/bundle/<host>/` (Windows: static C runtime, no Visual C++ runtime
   needed; Linux: linked against glibc 2.28; macOS 11 or later, with no archive: games are
   built with Apple's clang). The archive is the pinned Zig named in `xtask/src/toolchain.rs`,
   from ziglang.org; the task checks its SHA-256.
2. `cargo xtask release` stages the bundle with `THIRD-PARTY-NOTICES.txt` and our licences and
   builds the download in `target/dist/`. The notices come from `Cargo.lock`; the task fails if
   a crate's licence is not on the allow list in `xtask/src/notices.rs`, a crate ships no usable
   text, or a test-only crate (oracle, c-oracle: Musashi, ymfm) is in the tree. `--dirty` skips
   the clean-commit check for trying the packaging. It needs:
   - Windows: Inno Setup 7, in its default folder or named by `ANYGENESIS_ISCC`.
   - Linux: appimagetool, on PATH or named by `ANYGENESIS_APPIMAGETOOL`;
     `ANYGENESIS_APPIMAGE_RUNTIME` names a pinned runtime, else it downloads the newest.
   - macOS: the Command Line Tools, and dmgbuild on PATH or named by `ANYGENESIS_DMGBUILD`,
     installed with `pip install --require-hashes -r packaging/macos/requirements.txt`.

A local macOS image is signed ad hoc only, so Gatekeeper blocks it once it has been downloaded.

## Code signing

Nothing is signed for Windows yet. Signing the installer and our programs would not cover
zig.exe or the games users build, so Smart App Control still blocks those. Options for later:
Azure Artifact Signing, SignPath Foundation (open-source projects), or an OV certificate.

`package-macos.yml` builds the disk image ad hoc in its `package` job, without secrets. For a
tag, or a hand run with `signed=true`, its `sign` job then signs both programs and the image
with the Developer ID, has Apple notarize the app and the image, staples both, and fails unless
`codesign`, `spctl` and `stapler` accept the finished file. A tag never falls back to an ad hoc
image. The job runs `.github/scripts/sign-macos.sh` with Apple's tools only. Games a user builds
are signed ad hoc by the linker and, never having been downloaded, are not quarantined.

The secrets are in the environment `macos-signing` (repository Settings > Environments):

- Required reviewer: Mehran, with "Prevent self-review" off, since nobody else can approve.
- Deployment branches and tags: the branch `main` and the tag pattern `v*`, nothing else.

| Name | Kind | Holds |
|------|------|-------|
| `MACOS_CERTIFICATE_P12` | Secret | The Developer ID Application certificate with its private key, as base64 of the `.p12` |
| `MACOS_CERTIFICATE_PASSWORD` | Secret | The password the `.p12` was exported with |
| `NOTARY_KEY` | Secret | The text of the App Store Connect API key's `.p8` file (a team key) |
| `NOTARY_KEY_ID` | Secret | That key's ID |
| `NOTARY_ISSUER_ID` | Secret | The issuer ID shown above the team keys |
| `APPLE_TEAM_ID` | Variable | The 10-character team ID, which the finished file is checked against |

The certificate and the key are the ones Allot is signed with; its `docs/runbook.md` says how
they are made, renewed and revoked.

```bash
base64 -i DeveloperID.p12 | gh secret set MACOS_CERTIFICATE_P12 --env macos-signing --repo meh7an/AnyGenesis
gh secret set MACOS_CERTIFICATE_PASSWORD --env macos-signing --repo meh7an/AnyGenesis
gh secret set NOTARY_KEY --env macos-signing --repo meh7an/AnyGenesis < AuthKey.p8
gh secret set NOTARY_KEY_ID --env macos-signing --repo meh7an/AnyGenesis
gh secret set NOTARY_ISSUER_ID --env macos-signing --repo meh7an/AnyGenesis
gh variable set APPLE_TEAM_ID --env macos-signing --repo meh7an/AnyGenesis
```
