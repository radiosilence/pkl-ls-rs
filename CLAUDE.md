# pkl-ls-rs

A language server for [Pkl](https://pkl-lang.org), ported from [pkl-lsp](https://github.com/apple/pkl-lsp). README.md has the settings and the differences. The [kōan standard](https://github.com/radiosilence/koan/blob/main/STANDARD.md) applies throughout.

## Git

Every change is a squash-merged pull request with signed commits. `main` is merged into a branch; a pushed branch is never rebased or force-pushed. Titles say what the change does, in sentence case.

## Changelog

`CHANGELOG.md` is generated from `changelog.d/` by `mise run changelog`; never edit it by hand. Each pull request adds one fragment, `changelog.d/unreleased/<section>/<pr>-<slug>.md`, holding one `- **Lead.** Detail.` line.

## Releasing

`mise run release patch|minor|major|X.Y.Z`, or the **Release** workflow, opens a `release-vX.Y.Z` pull request that sets the version and cuts the changelog. Merging it releases: CI builds six platforms, signs and notarises the macOS ones, publishes the crate, then the GitHub release with checksums and provenance, and updates the formula in `radiosilence/homebrew-tap`. A release that failed part way is retried by re-running its failed jobs, or by running **CI/CD** on `main`, which releases whatever version is not out. Once the crate is on crates.io only the first works, unless `main` has not moved: a version's crate and archives must come from one commit, and the release fails otherwise.

crates.io takes the crate by trusted publishing: it trusts `ci-cd.yml` in this repository, run in the `crates-io` environment, which only `main` may use, so no registry token is kept. That is configured in the crate's settings on crates.io, which exist only once a version has been published by hand.

It needs these repository secrets. Without them a release fails rather than shipping something unsigned; nothing else uses them.

| Secret | For |
| --- | --- |
| `RELEASE_TOKEN` | A fine-grained token with contents and pull requests read and write here, and contents on `homebrew-tap`. A pull request opened with the workflow's own token starts no workflows |
| `MACOS_CERTIFICATE_P12`, `MACOS_CERTIFICATE_PASSWORD` | The Developer ID Application certificate |
| `APPLE_API_KEY_P8`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER_ID` | The App Store Connect key that notarises |

## CI/CD

One workflow, `.github/workflows/ci-cd.yml`, ending in `Checks`, the only required status. `changes` decides which domains a diff touches (`rust`, `changelog`, `workflows`, `deps`), each an allowlist of paths; a new top-level source directory must be added there. It also decides whether the run releases: a push to `main` that changes the version publishes it once `Checks` has passed. A pull request runs the checks on Linux and builds nothing; every platform is built, and the audit runs, on `main`.

## Check

- `mise run check`: everything CI checks but the advisory audit. `mise run fast` takes seconds and is what the hooks in `hk.pkl` run.
- `tests/snippets/` holds pkl-lsp's and Pkl's own test files, unchanged. An answer that differs from theirs on purpose is listed, with its reason, beside the test that reads them.

## Vendored files

`grammar/` is tree-sitter-pkl's generated parser and `stdlib/` is Pkl's standard library, both copied from their release tags and never edited here. NOTICE names the versions.
