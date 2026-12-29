# Changelog

## 0.2.4

### Internal

- **One formatting check before a push.** The Claude Code hook that ran before a push is gone, because hk's pre-push hook checks the formatting whoever pushes.

## 0.2.3

### Changed

- **The README shows what it describes**, with pictures of hints, completion and signature help in Zed.

### Internal

- **Renovate alone updates dependencies.** Dependabot opened the same updates beside it.

## 0.2.2

### Fixed

- **Code cannot crash the server by leading too far.** A chain of some 100,000 `local` properties, each the value of the one before, overflowed its stack. After some thousands the type is now `unknown`.
- **What has no written type is shown with that of its value**, through as many modules as it takes, as with `Builtins.arbitre` in an `hk.pkl`, which was `unknown`. Completion, hints and going to definitions know it too. It stays `unknown` where another module can have replaced the value, and problems are still found by written types alone.

## 0.2.1

### Added

- **`pkls completions`** prints completions of the commands for bash, zsh, fish, PowerShell and Elvish. Homebrew installs them for the first three.

## 0.2.0

### Added

- **Imports from `hk:` work without a setting** where [hk](https://hk.jdx.dev) 2.14 or later is installed: its modules are read with `hk read`, so an `hk.pkl` has completion, types and navigation. pkl-lsp reports such imports as missing.
- **`pkls check` and `pkls fmt`** report problems and format modules without an editor, for a terminal, a git hook or CI. `check` can write its findings as GitHub Actions annotations.

## 0.1.1

### Changed

- **The server is called `pkls`.** So are its crate, its Homebrew formula and its archives, which were `pkl-ls-rs` in 0.1.0. An editor has to run `pkls`, and projects have to be synced once more, as what `pkl` said about them is kept under the new name.

## 0.1.0

### Added

- **A language server for Pkl in one native binary.** pkl-lsp, ported from Kotlin with its tests and its settings, so that it needs no Java, starts at once and takes a fraction of the memory. It adds references, renaming, updating imports when a file moves, signature help, parameter hints, hierarchies of calls and types, an outline, folding, links, colours by meaning, and formatting a selection. The README compares the two in full.
