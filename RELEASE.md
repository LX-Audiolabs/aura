# Release checklist

Use this checklist for each AURA release. Record the target version, release
commit, and check results in the release PR. Unchecked items keep the release open;
if a check does not apply, record why.

## Prepare the candidate

- [ ] Choose the SemVer version from the changes since the last published release.
  Root `Cargo.toml` (`[workspace.package].version`) is the version source of truth.
  Keep internal workspace dependency versions and `Cargo.lock` consistent.
- [ ] Move the changes being released from `[Unreleased]` into a dated version
  entry in [CHANGELOG.md](CHANGELOG.md). Leave later changes under `[Unreleased]`.
- [ ] Include migration notes in that version's changelog entry: affected APIs,
  before/after usage, parameter IDs, saved-state compatibility, and audible DSP
  changes where relevant. State explicitly when no migration is required.
  Never renumber shipped parameter IDs or silently break saved sessions.

## Verify documentation against the candidate

- [ ] Review [README.md](README.md) and [CLAP-GUIDE.md](CLAP-GUIDE.md) together.
  Check parameter macros, `PluginLogic` signatures, feature names, package names,
  CLI commands, and local links against the release source.
- [ ] Reconcile [CLAP-SUPPORT.md](CLAP-SUPPORT.md) with extension dispatch, host
  queries, tests and recorded host runs. Update pass/skip/failure counts; retain
  explicit unknowns instead of inferring support from a validator pass.
- [ ] Update their API baseline, checkout version, and verification date accurately.
  A candidate must not be described as published before crates.io confirms it.
  Keep published examples and versioned docs.rs links on the published API;
  clearly label any upcoming API separately.
- [ ] Compile the Rust samples in both pages against their stated dependency
  versions. `cargo test --locked -p aura-docs` compiles README and CLAP-GUIDE Rust
  fences against the checkout and checks example consistency. Verify published
  dependency versions separately; review shell/manifest examples and other
  Markdown manually. Workspace doc-tests alone do not cover Markdown files.
- [ ] Check migration instructions against the previous published API and state
  format. Add a focused regression or round-trip test when behavior changes.
- [ ] Run the [manual Forgejo semver workflow](.forgejo/workflows/semver.yml) on
  the candidate commit, or run the command below locally. Record baseline versions
  from its output. Resolve unintended API breaks; intentional breaks require the
  appropriate version bump and migration notes, not suppressed checks.
- [ ] Run the checks below on the candidate and record results, toolchain, and OS.
  Verify the declared MSRV when changing Rust requirements or dependencies.

```bash
cargo fmt --all -- --check
cargo build --workspace
cargo test --workspace
cargo test --workspace --doc
cargo test --locked -p aura-docs
cargo clippy --workspace --all-targets -- -D warnings
git diff --check
```

Use supported platform/backend configurations; do not enable all mutually
exclusive renderer features together. Record any platform exclusions and the
corresponding check on a supported OS. PR CI checks README/guide Rust examples
on every PR, plus formatting, Clippy, and workspace doc-tests for code changes;
it does not replace this release checklist. Other Markdown coverage remains
follow-up work. Run `cargo aura validate <path.clap>`
locally when changing the wrapper or plugin behavior; it is not a default
Forgejo push/PR job.

### API compatibility check

The manual `semver` workflow uses `cargo-semver-checks` **0.51.0** and compares
publishable workspace libraries against their latest eligible crates.io versions.
It does not run on normal PRs or tag pushes. Check the same candidate SHA before
release; a local pass does not imply a Forgejo run has happened.

```bash
cargo semver-checks --workspace --default-features
# Reproduce a comparison against a specific shared release:
cargo semver-checks --workspace --default-features --baseline-version 0.14.6
```

Use `cargo install cargo-semver-checks --version 0.51.0 --locked` if needed.
Update the tool pin deliberately with Rust toolchain upgrades: rustdoc JSON
compatibility depends on the tool version. See the
[tool documentation](https://github.com/obi1kenobi/cargo-semver-checks).

Default features avoid mutually exclusive renderer backends. This checks the
default FemtoVG-wgpu UI path, not GL/Skia/software, and the umbrella's default DSP
surface, not its optional `clap`/`vst3`/`lv2` re-exports. Publishable format crates
are checked directly; `publish = false` crates and examples are excluded by the
tool. This is a Rust API check, not a test of sound, saved states, host behavior,
MSRV, or every possible API break. For pre-1.0 crates, an incompatible change
requires a minor version bump (`0.14.x` to `0.15.0`).

Initial local comparison (2026-11-28, Windows x86_64, Rust 1.99.1, tool 0.51.0):
12 library crates checked against 0.14.6; 11 passed, `lx-aura-dsp` failed two
lint categories. This is not a release pass. The derive proc-macro's expansion
behavior and non-default features need separate tests.

- [x] Restore `DspError` variant-order compatibility: append
  `InvalidFilterParameters` after all five published variants. Fixed bincode
  fixtures test encoding and decoding against 0.14.6's ordering.
- [x] Accept the intentional `FtzDazGuard` type relocation and loss of
  `Send`/`Sync`; retain the shared thread-bound core guard and its DSP re-export.
  The workspace release is **0.15.0**, with migration instructions
  in [CHANGELOG.md](CHANGELOG.md). Do not restore cross-thread movement to
  satisfy a compatibility check.

0.15.0 candidate checks (2026-11-28): source matrix reconciled with all locked
CLAP extension modules; 32 CLAP unit tests pass. Full Windows/debug validator
runs across five smoke plugins report 169 passes, 51 skips, zero failures.
`cargo publish --workspace --dry-run --allow-dirty --locked` packaged and verified
all 13 publishable crates against registry dependencies. Linux/macOS DAW checks
and a fresh Rust 1.95/MSRV run are not part of this local evidence.

Follow-up verification for 0.15.0 (same local environment): workspace build,
tests including doc-tests, Clippy `--all-targets -- -D warnings`, and the
README/guide consumer sample passed. The normal workspace semver run against
0.14.6 accepts the version bump and skips breaking-change lints. A stricter DSP
run with `--release-type minor` executes 202 checks: 201 pass, with only the
accepted guard `struct_missing` report remaining. The enum-order report is gone.

All 13 publishable workspace crates were uploaded to crates.io as 0.15.0 on
2026-11-28, from release commit `7d952da`. Published-version documentation is
updated in a follow-up commit; the release tag stays on the packaged source.
Registry API confirms every version is available and not yanked. The standalone
gain consumer passes against `lx-aura = "=0.15.0"` from crates.io, including
stereo processing and state round-trip. docs.rs pages were still returning 404
at the initial post-publication check; hosted API-doc verification remains open.

No lints are suppressed. The Forgejo semver workflow has not yet run; its runner
installs the pinned tool if absent or at a different version.

## 0.16.0 candidate verification (2026-12-04)

Source commit: `adb14f1612bcf305ae71950298ea8c5e5b5429a2`.
The release documentation update follows that commit; source and manifests
are unchanged. After the documentation update, `git diff --check` and
`cargo test --locked -p aura-docs` passed again, including README/guide doc-tests.
Workspace and all 13 publishable crates use `0.16.0`.
The pre-publication crates.io API check on this date returned `0.15.0` for all
13 crates. Publication results are recorded below.

Environment: Windows x86_64 MSVC, Rust/Cargo 1.99.1, default renderer features,
local `rust-lld` linker override. Checks below ran on the source commit above:

| Check | Result |
|-------|--------|
| `cargo fmt --all -- --check`; `git diff --check` | Passed |
| `cargo build --workspace --locked` | Passed |
| `cargo test --workspace --locked` | 783 tests passed across unit, integration and doc-tests, including `aura-docs`; zero failures |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Passed |
| `cargo semver-checks --workspace --default-features` (0.51.0) | Exit 0 against 0.15.0; 12 libraries checked; breaking-change lints skipped for the pre-1.0 minor bump; derive expansion covered separately by workspace tests |
| `cargo publish --workspace --dry-run --locked` | All 13 publishable crates packaged and built from their archives; uploads aborted by dry-run |
| `clap-validator validate` on five freshly built debug smoke libraries | Exit 0; 167 passed, 51 skipped, 2 warnings, zero failures; details in [CLAP-SUPPORT.md](CLAP-SUPPORT.md#verification-and-host-evidence) |

Warnings and coverage limits:

- Packaging reports yanked `pin-project-lite 0.2.17` in `Cargo.lock`.
  The locked dry-run succeeds; the lockfile was retained for this verification.
- Validator warnings: scan time 481 ms and smoke-gain denormal processing
  2.02 times slower. Builds ran concurrently, so timing needs an idle-machine
  recheck before drawing performance conclusions.
- `aura-build` excludes `tests/preview_assets.rs` from its published archive;
  Cargo reports that test as ignored during packaging. The workspace test run
  covers it.
- Rust 1.95/MSRV, Linux/macOS, alternate renderers and fresh DAW sessions
  were not verified in this run. GUI lifecycle and product-specific state
  migration remain outside the validator evidence. See the host matrix.
- README/guide checkout samples are covered by `aura-docs`. Registry consumer
  verification follows the upload; see publication results below.

Release migration and state-load timing are documented in
[CHANGELOG.md](CHANGELOG.md#0160---2026-12-04). No parameter IDs or state-envelope
version are changed by the final CLAP fixes. Semver acceptance alone does not
prove source, host or saved-session compatibility.

### 0.16.0 publication (2026-12-04)

`cargo publish --workspace --locked` completed with exit code 0 from release
commit `5ad2f2b037c0d723e1f6aa68f5711d6242201910`. All 13 publishable crates
are available as 0.16.0 and not yanked, verified through the crates.io version
API. The annotated `v0.16.0` tag identifies that packaged commit; subsequent
published-version documentation belongs in a separate commit.

An independent temporary consumer using `lx-aura = "=0.16.0"` with the CLAP
feature built and ran against registry dependencies. Params derive and a
parameter state round-trip passed. README and CLAP-GUIDE now use the published
0.16.0 baseline.

The initial versioned docs.rs check returned HTTP 404; hosted documentation
verification remains open. Forgejo is unreachable outside the homelab, so its
tag workflow and CLI asset remain pending. Direct GitHub synchronization was
explicitly authorized for this release. The platform and timing limitations
above still apply.

## 0.16.1 publication (2026-12-05)

`cargo publish --workspace --locked` completed from release commit
`6a30e288c273e3be1bba07487537f471c85e82d8`. All 13 publishable crates are
available as 0.16.1 and not yanked (`lx-aura` crates.io API). The annotated
`v0.16.1` tag identifies that packaged commit. Follow-up documentation
(Linux VST3 ship path, LV2 WIP, published baseline) lives on later `main`
commits and must not move the tag.

Workspace checks for 0.16.1: `cargo fmt --all -- --check`, Clippy
`--workspace --all-targets -- -D warnings`, and
`cargo test --workspace --exclude lx-aura-lv2` passed on Windows. CLAP
validator and DAW host matrices were not rerun for this patch.

## 0.17.0 publication (2026-12-08)

`cargo publish --workspace --locked` completed from release commit
`24d9caa7171e6e254128dd819997f5ce515f726c`. All 13 publishable crates are
available as 0.17.0 and not yanked (`lx-aura` crates.io API). The annotated
`v0.17.0` tag identifies that packaged commit. Follow-up documentation
(published baseline) lives on later `main` commits and must not move the tag.
Forgejo `git push origin main --tags` failed from this machine (`192.168.129.29:3000`
unreachable); retry from a host that can reach origin.

Workspace checks for 0.17.0: `cargo fmt --all --check`, Clippy
`--workspace --all-targets -- -D warnings`, and `cargo test --workspace`
passed on Windows. `cargo test --locked -p aura-docs` passed. CLAP
validator and DAW host matrices were not rerun for this minor.

## 0.17.1 publication (2026-12-10)

`cargo publish --workspace --locked` completed from release commit
`7cba4699ea3380c90bc7926ca6e3f51359a6c81c`. All 13 publishable crates are
available as 0.17.1 and not yanked (`lx-aura` crates.io API
`newest_version=0.17.1`). Annotated tag `v0.17.1` points at that commit and was
pushed to Forgejo. Follow-up documentation (this section, README / CLAP-GUIDE
published baseline) lives on later `main` commits and must not move the tag.

Workspace checks for 0.17.1 (Windows, rustc 1.100.1): `cargo fmt --all --
--check`, Clippy `--workspace --all-targets --locked -- -D warnings`,
`cargo test --workspace --locked` (0 failed), `cargo test --workspace --locked
--doc`, `cargo semver-checks --workspace --default-features
--baseline-version 0.17.0` (all lib crates 202 pass; `lx-aura-derive` skipped,
no lib target), `cargo hack check --each-feature --locked` excluding exclusive
backend crates, plus separate baseview/editor/smoke-gain backend feature checks.
`cargo publish --workspace --dry-run --locked` then real publish both EXIT 0.

Known non-blockers: `cargo audit` 6 transitive advisories (`pulldown-cmark`,
`serde_json`, `url`) + yanked lock pins (`serde` 1.0.229, `pin-project-lite`);
`cargo deny check` fails without `deny.toml`; `cargo msrv verify` fails on 1.95
because `tools/aura-docs` uses `default-features = false` on a workspace dep.
CLAP validator and DAW host matrices were not rerun for this patch.

## 0.17.2 publication (2026-12-11)

`cargo publish --workspace --locked` completed from release commit
`6a5b7dd`. All 13 publishable crates are available as 0.17.2 and not yanked
(`lx-aura` crates.io API). The annotated `v0.17.2` tag identifies that packaged
commit. Follow-up documentation (this section, README / CLAP-GUIDE published
baseline) lives on later commits and must not move the tag.

Workspace checks for 0.17.2 (Windows): `cargo fmt --all -- --check`,
`cargo build --workspace --locked`, `cargo test --workspace --locked` (0 failed),
`cargo test --workspace --locked --doc`, `cargo test --locked -p aura-docs`,
`cargo clippy --workspace --all-targets --locked -- -D warnings`,
`cargo publish --workspace --dry-run --locked` then real publish EXIT 0.
CLAP validator and DAW host matrices were not rerun for this patch.

## 0.18.1 publication (2026-12-13)

`cargo publish --workspace --locked` completed from release commit
`350b3e8`. All 14 publishable crates are available as 0.18.1 and not yanked
(`lx-aura` crates.io API `newest_version=0.18.1`). The annotated `v0.18.1`
tag identifies that packaged commit. Follow-up documentation (this section,
README / CLAP-GUIDE published baseline) lives on later commits and must not
move the tag.

Workspace checks for 0.18.1 (Windows): `cargo fmt --all -- --check`,
`cargo test --workspace --locked` (0 failed), `cargo test --locked -p aura-docs`,
`cargo clippy --workspace --all-targets --locked -- -D warnings`,
`cargo publish --workspace --dry-run --locked` then real publish EXIT 0.
openDAW Open UI (Helmira + smoke-gain) passed human verify. CLAP validator,
`cargo semver-checks`, and DAW host matrices were not rerun for this patch.

## 0.18.0 publication (2026-12-13)

`cargo publish --workspace --locked` completed from release commit
`7de9afc`. All 14 publishable crates are available as 0.18.0 and not yanked
(`lx-aura` crates.io API `newest_version=0.18.0`; new crate `lx-aura-webclap`).
The annotated `v0.18.0` tag identifies that packaged commit. Follow-up
documentation (this section, README / CLAP-GUIDE published baseline) lives on
later commits and must not move the tag.

Workspace checks for 0.18.0 (Windows, rustc 1.100.1): `cargo fmt --all --
--check`, `cargo build --workspace --locked`, `cargo test --workspace --locked`
(0 failed), `cargo test --locked -p aura-docs`,
`cargo clippy --workspace --all-targets --locked -- -D warnings`,
`cargo semver-checks --workspace --default-features --baseline-version 0.17.2`
(existing libs; `lx-aura-webclap` excluded — first publish),
`cargo publish --workspace --dry-run --locked` then real publish EXIT 0.
openDAW Studio Import of packed smoke-gain / smoke-synth `.wclap.tar.gz` passed
human verify. CLAP validator and DAW host matrices were not rerun for this minor.

## Publish and verify

- [ ] Confirm the release commit contains the intended code, docs, migration
  notes, and changelog. Complete the checks before publication.
- [ ] Publish the intended publishable crates in dependency order and verify
  the target versions on crates.io. Do not publish path-only crates or examples.
- [ ] Create an annotated `vX.Y.Z` tag on the verified release commit and push
  the release branch and tag to Forgejo (`origin`). GitHub synchronization uses
  the Forgejo mirror; do not push to GitHub directly from this checkout.
- [ ] Verify the Forgejo tag workflow and attached CLI artifact. That workflow
  builds `cargo-aura`; it does not publish the framework crates to crates.io.
- [ ] Verify versioned docs.rs pages and a clean consumer build from crates.io.
  Update README and CLAP-GUIDE published-version statements together once the
  publication is confirmed, and recheck examples if the baseline changes.
  If a follow-up docs commit is necessary, keep it distinct from the release tag;
  do not move an already published tag.
