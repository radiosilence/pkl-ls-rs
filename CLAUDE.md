# pkls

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
- `tests/snippets/` holds pkl-lsp's and Pkl's own test files, unchanged. An answer that differs from theirs on purpose is listed, with its reason, beside the test that reads them, and an entry that no longer differs fails too.
- `tests/suite/upstream/` is pkl-lsp's test classes, and `tests/suite/features/` what this server adds. Both ask the library. `tests/server/` starts the program and speaks to it as an editor does, and `tests/command.rs` runs its commands. No test uses the network, or a `pkl` that is installed.
- `tests/bench.py` times this server against pkl-lsp. [BENCHMARKS.md](BENCHMARKS.md) has the results.

## Layout

One loop in `src/server/` owns every module and answers from them in turn. Whatever takes long (downloads, `pkl`, external readers) runs on the threads of `jobs.rs`, which send the loop an `Event`.

- `syntax/`: a module's text, tree and positions. `ast.rs` is what the rest reads trees through. Offsets are bytes everywhere; `lines.rs` turns them into an editor's positions at the edges.
- `format/`: the formatter, which has a lexer and a parser of its own as it keeps every comment, and shares nothing with `syntax/`.
- `workspace/`: every module that is known, open or not. A `Place` says where a module is: a file, a zip archive, the standard library, the web or an external reader. Whatever is not there yet is noted as a `Want`, which the server fetches and hands back as a `Delivery`.
- `analysis/`: what names mean and what types expressions have, computed when asked for and kept until the next change. `scope.rs` walks outwards from a name, `query.rs` finds the type of what it stands for there, `expected.rs` what type would fit, and `relations.rs` compares types.
- `diagnostics/`: one file for each kind of problem, with its fixes.
- `features/`: one file for each question an editor can ask, answered by a method of `Request`.
- `command/`: `pkls check` and `pkls fmt`, which use the same library without a server. `fetch.rs` gets what either wants from the web or a reader.
- `sync/`: asks `pkl` about projects, and keeps the answers. `readers/`: runs external readers and speaks their protocol.

## Invariants

- **What pkl-lsp and `pkl format` answer is answered alike**, unless the reason not to is written beside the test. README.md lists the differences that a user can notice.
- **Working code has no errors.** pkl-pantry is the check: open all of it and compare the problems with those of pkl-lsp. A type that is not known is `Unknown`, which fits anything, and so is what has no written type, as Pkl's reference has it: a module that amends another can put any value there. `Analysis::presuming` takes the type of the value instead, but only for the very module that has the value (`presumed.rs`); it is for showing things and never for finding problems.
- **Nothing blocks the loop**, neither the network, `pkl` nor a reader. What is on its way is not reported as missing.
- **Nothing runs without the user's say.** `pkl` evaluates projects only when asked to, and what it says is kept in the user's cache folder: it names programs to run, which a cloned repository must not be able to bring. The exception is `hk read`, for modules from `hk:`: it is a program the user installed, never one from an open repository, runs in the home directory, where a version manager reads the user's own configuration, and serves only modules.
- **No input overflows the stack or takes quadratic time.** The formatter limits how deep code can nest, and answers to the editor stop at `MAX_NESTING` levels, since clients refuse JSON that is nested too deep.
- **Settings keep pkl-lsp's names**, and requests of its own such as `pkl/fileContents` its shapes, so an extension made for it works with this server.
- **Pkl describes projects in an order of its own**, so every answer names its file.
- **The release archive names are a contract with whatever downloads them**: `pkls-<target>.tar.gz`, or `.zip` on Windows.

## Vendored files

`grammar/` is tree-sitter-pkl's generated parser and `stdlib/` is Pkl's standard library, both copied from their release tags and never edited here. NOTICE names the versions.
