# pkls

A language server for [Pkl](https://pkl-lang.org): diagnostics, completion, navigation, renaming and formatting. It is a port of Apple's [pkl-lsp](https://github.com/apple/pkl-lsp) to Rust, takes the same settings, and does more with what it knows about a module.

## Why use it

- **You can change a module without breaking it.** Rename a property, class or import wherever it is used, or move a file and have the imports that lead to it follow. A name that would clash is refused.
- **It answers questions pkl-lsp does not.** Where something is used, what a class is extended by, what a method takes while you type the call, and what a property is when the type is not written down.
- **It keeps up with you.** On a module of 1,100 lines, problems are known 3 ms after an edit, against 42 ms.
- **It is one small binary.** pkl-lsp needs Java. This starts in 6 ms rather than 245, and has 25 MB in use with 200 modules open rather than 3.3 GB.

[Speed](#speed) and [Capabilities](#capabilities) compare the two in full, and [Differences](#differences) lists where they do not give the same answer.

## Quick start

```sh
brew install radiosilence/tap/pkls
# or
mise use -g github:radiosilence/pkls
# or
cargo install --locked pkls
```

Then have your editor run `pkls`, without arguments. In Zed, install the [Pkl extension](https://github.com/Moshyfawn/pkl-zed) and put this in the settings:

```json
{
  "lsp": {
    "pkl": {
      "binary": { "path": "pkls" }
    }
  },
  "languages": {
    "Pkl": {
      "inlay_hints": { "enabled": true },
      "semantic_tokens": "combined"
    }
  }
}
```

[Editors](#editors) has the rest.

Projects with dependencies also need [`pkl`](https://pkl-lang.org/main/current/pkl-cli/index.html#installation) on the `PATH`, which says what the dependencies are and downloads them. The server asks before it runs it. Everything else works without.

## What it does

Types that are not written down are shown among the code, in Zed here:

![A Pkl module in Zed. The types of its properties, of the parameters of its functions and of the variables of a for generator are shown in grey, as are the names of a method's parameters](docs/hints.png)

They are worked out through as many modules as it takes, and a method says what it takes while you call it:

| Completion and hover | Signature help |
| --- | --- |
| ![A pop-up says that Builtins.actionlint, from a module of hk's, is a Step, above a list of completions with their types](docs/completion.png) | ![A pop-up shows the parameters, result and documentation of String.replaceFirst, with the second parameter in bold](docs/signature.png) |

Everything pkl-lsp does, and:

- **References**, across the workspace, and highlights of the same thing in a module. They follow what a name means, so two properties with the same name in two classes are two things.
- **Renaming**, with the same care. Names that are not plain identifiers are put in backticks, and an import without `as` is given one.
- **Moving files.** When the editor renames a module or its folder, imports of it are changed, and so are those in it.
- **Completion that fits.** Types where a type goes, only classes that can be extended after `extends`, the values of a union of strings, the keys a mapping can have, and keywords only where they are allowed.
- **Signature help and inlay hints**: parameters while a call is typed, and the types that are not written down.
- **Hierarchies** of calls and of types, and going to the type or the implementations of something.
- **Outline, workspace symbols, folding, growing the selection by syntax, and links** in imports.
- **Colours by meaning**, which tell classes, properties, methods and parameters apart and mark what is deprecated.
- **More fixes**, among them implementing the abstract members of a class, and removing a cast, a `!!` or a `??` that does nothing.
- **Formatting a selection.** Formatting changes only the lines that need it, so folds and the caret stay where they are.

Files that are ignored by git are left out when the workspace is searched.

## Speed

Medians on an M1 Pro against pkl-lsp 0.10.0, on Apple's [pkl-pantry](https://github.com/apple/pkl-pantry). The requests are for a module of 1,100 lines.

| | pkl-lsp | pkls |
| --- | ---: | ---: |
| Start | 245 ms | 5.8 ms |
| Start, open a module and know its problems | 978 ms | 18 ms |
| From an edit to the problems | 42 ms | 2.6 ms |
| Formatting | 1.5 ms | 0.8 ms |
| Completion | 2.6 ms | 1.7 ms |
| Hover, definition | 0.1 ms | 0.1 ms |
| Memory, one module open | 262 MB | 13 MB |
| Memory, 200 modules open | 3,290 MB | 25 MB |

[BENCHMARKS.md](BENCHMARKS.md) has the ranges and how they were measured.

## Capabilities

As each server lists them when it starts.

| | pkl-lsp | pkls |
| --- | :-: | :-: |
| Diagnostics and quick fixes | ✓ | ✓ |
| Completion, hover, definition | ✓ | ✓ |
| Formatting | ✓ | ✓ |
| Projects, packages, external readers | ✓ | ✓ |
| Several workspace folders | ✓ | ✓ |
| Semantic tokens | names of properties | ✓ |
| Changes sent in part rather than as the whole file | | ✓ |
| References, highlights, rename | | ✓ |
| Declaration, type definition, implementation | | ✓ |
| Outline, workspace symbols | | ✓ |
| Signature help, inlay hints | | ✓ |
| Call hierarchy, type hierarchy | | ✓ |
| Document links | | ✓ |
| Folding, selection ranges | | ✓ |
| Formatting a selection | | ✓ |
| Updating imports when a file moves | | ✓ |
| Columns in UTF-8 | | ✓ |

## Editors

### Zed

The settings in [Quick start](#quick-start) have the existing Pkl extension start this server, so it needs no extension of its own. Zed does not pass `settings` on to the server of an extension; put them under `initialization_options`, and restart the server after changing them:

```json
"lsp": {
  "pkl": {
    "binary": { "path": "pkls" },
    "initialization_options": { "pkl": { "modulepath": ["lib"] } }
  }
}
```

### Pkl in Markdown and other files

[kakehashi](https://github.com/atusy/kakehashi) gives language servers the code blocks in other files. Run `kakehashi language install pkl`, then add this to `~/.config/kakehashi/kakehashi.toml`:

```toml
[languageServers.pkl]
cmd = ["pkls"]
languages = ["pkl"]
```

In Zed, [zed-kakehashi](https://github.com/radiosilence/zed-kakehashi) runs it, with the same settings under `lsp.kakehashi.initialization_options.languageServers`:

```json
"pkl": { "cmd": ["pkls"], "languages": ["pkl"] }
```

### Neovim

With [pkl-neovim](https://github.com/apple/pkl-neovim):

```lua
vim.g.pkl_neovim = { start_command = { "pkls" } }
```

Without it, from Neovim 0.11 on:

```lua
vim.lsp.config("pkl", {
  cmd = { "pkls" },
  filetypes = { "pkl" },
  root_markers = { "PklProject", ".git" },
})
vim.lsp.enable("pkl")
```

### Helix

```toml
[language-server.pkls]
command = "pkls"

[[language]]
name = "pkl"
language-servers = ["pkls"]
```

### VS Code

Apple's extension only starts a server that is a Java program, so it cannot run this one.

## On the command line

```sh
pkls check              # the problems of every module here
pkls check --strict     # exit with 1 for warnings and hints too
pkls fmt                # format every module here
pkls fmt --check        # list those that are not formatted
```

Both take files and directories, and leave out what git ignores. They exit with 1 if they find something and with 2 if they cannot run. `pkls check` reports what an editor shows, one line for each problem that starts with `path:line:column`, and fetches what is imported from `https:` and `hk:`. It does not evaluate anything, so a constraint that depends on more than literals is left to `pkl eval`.

`pkls check --sync` runs `pkl` first, to find out what projects depend on and download it. Without it, `check` knows what was synced before, here or in an editor. `--annotate` writes problems as GitHub Actions reads them, so in a workflow:

```yaml
- run: pkls check --sync --annotate
```

`pkls fmt` writes what `pkl format` does, and `pkls fmt -` formats standard input.

Homebrew installs completions for bash, zsh and fish. Otherwise the program prints them, for PowerShell and Elvish too:

```sh
pkls completions zsh > ~/.zfunc/_pkls    # with ~/.zfunc on $fpath
pkls completions bash > ~/.local/share/bash-completion/completions/pkls
pkls completions fish > ~/.config/fish/completions/pkls.fish
```

## Settings

| Setting | |
| --- | --- |
| `pkl.cli.path` | The `pkl` command, if it is not the one on the `PATH` |
| `pkl.formatter.grammarVersion` | `"2"`, the default, writes trailing commas, which Pkl reads from 0.30 on. `"1"` does not |
| `pkl.modulepath` | Directories and archives in which `modulepath:` imports are looked up |
| `pkl.projects.excludedDirectories` | Patterns for directories to leave out when looking for projects |
| `pkl.externalModuleReaders` | External readers by scheme, each with an `executable` and `arguments`. `hk:` needs none where [hk](https://hk.jdx.dev) 2.14 or later is installed |

They are read through `workspace/configuration`, or from the `initializationOptions` for an editor that does not answer that.

`// noinspection TypeMismatch` on the line above turns warnings and hints of a kind off there; errors are always reported. The kinds are `UnresolvedElement`, `TypeMismatch`, `UnsupportedFeature` and `ExternalReaderError`, and a quick fix writes the comment.

The commands `pkl.syncProjects` and `pkl.downloadPackage` are offered to editors whose Pkl extension does not have them.

### What it runs

`pkl` evaluates a project only after you agree to sync it. External readers are started for the schemes that your settings or a synced project declare. `hk read` is started for a module that imports from `hk:`, if `hk` is on the `PATH` and not in the repository that is open, and always in your home directory; like an import from `https:`, one from `hk:/git/` is fetched, by hk. What `pkl` said about a project is kept in your own cache folder, so a repository cannot bring a reader that runs when it is opened. Modules imported from `https:` are fetched when something needs them.

## Differences

These are deliberate, and each is noted beside the test it departs from.

**Fewer false reports.** pkl-lsp says that a condition is always true or false where its types suggest it; this server only where it cannot be otherwise. It does not repeat a mismatch for what is inside, does not report as missing what is still being downloaded, and does not take brackets in the prose of a doc comment for links.

**Types.** Arithmetic goes by the class of its operands, so `Int + Float` is a `Float` and durations and data sizes keep their type. A member of a union has the types of all its alternatives. The variables of a `for` generator are not in scope in what it iterates over. Constraints are followed further. What has no written type is shown with that of its value, unless another module can have replaced that, and no problem is reported because of it.

**Projects.** Syncing is offered once for a project rather than for every file. A project that cannot be evaluated does not stop the others, and projects in directories ignored by git are left alone.

**Formatting.** The output is that of `pkl format` but where that would lose something: comments never swallow the code after them, and tokens that would be read as another are kept apart. Imports are sorted the same way whatever their order was. Formatting twice can still change a comment in an unusual place once more, as it can with `pkl format`.

**Limits.** What is read from a `Dynamic` cannot be followed back to its definition, so references do not find it.

## Tests

pkl-lsp's own tests were ported first, and Pkl's and pkl-lsp's snippet files are run unchanged. `mise run check` runs everything. `tests/pantry.py` compares the problems that both servers find in pkl-pantry.

## Licence

[MIT](LICENSE), with parts from Apple's Pkl projects under Apache-2.0; see [NOTICE](NOTICE).
