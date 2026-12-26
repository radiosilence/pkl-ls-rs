# Benchmarks

Run 2026-12-26 (ba5db66) on an Apple M1 Pro with 8 cores and macOS 27.0.1, at a load average of 5 to 6. pkl-lsp is 0.10.0 as Homebrew installs it, on OpenJDK 27.0.1.1. pkl-ls-rs is the release build. Both work on [pkl-pantry](https://github.com/apple/pkl-pantry) at `04f639691ed2`, which has 369 modules and 50,000 lines, with its projects synced beforehand.

| | pkl-lsp | pkl-ls-rs |
| --- | ---: | ---: |
| Starting, ms | 248 (239.4–258.6) | 5.8 (5.5–17.6) |
| Starting and checking a module, ms | 977 (955.4–991.4) | 18.3 (17.8–42.4) |
| Memory with that module open, MB | 246 | 13.2 |
| Checking it after the first edit, ms | 106 | 3.1 |
| Checking it after an edit, ms | 44.3 (39.8–54.5) | 2.6 (2.6–2.8) |
| Hover, ms | 0.1 (0.1–0.3) | 0.1 (0.1–0.1) |
| Definition, ms | 0.1 (0.1–0.1) | 0.1 (0.1–0.1) |
| Completion, ms | 2.6 (2.3–3.1) | 1.7 (1.6–1.7) |
| Formatting, ms | 1.5 (1.3–1.8) | 0.8 (0.8–0.8) |
| Memory with 200 modules open, MB | 2866 | 25.3 |
| Processor time for all of the above, s | 58.6 | 2.8 |

Each is a median, with the 5th to the 95th percentile in brackets where there is more than one measurement.

- The module is `com.github.actions/Workflow.pkl`, with 1,100 lines. Times are as an editor sees them, from sending a message until the answer, or the new problems, have arrived.
- Starting is measured 10 times. Starting and checking a module begins with the process as well.
- A Java program gets faster as it runs. The rows from "after an edit" to "Formatting" therefore leave out the first 300 of 400 rounds; the row for the first edit shows what comes before.
- Hover and definition are level: both servers keep what the check of the module found, and most of the time is spent on the messages.
- Memory is resident memory. Java's grows with what the machine has, as it only collects garbage when it must, so pkl-lsp would manage with less if it were told to.
- The processor time leaves out the runs that only start a server.

Linux, Windows and x86-64 were not measured, nor was syncing, which is spent in the `pkl` command for both.

With `pkl` and `pkl-lsp` on the PATH:

```sh
git clone https://github.com/apple/pkl-pantry
cargo build --release
python3 tests/bench.py pkl-pantry
```

## Problems found in working code

Run 2026-12-26 (ba5db66) on the same clone, with `python3 tests/pantry.py pkl-pantry`. Pantry's code is tested and released, so an error in it is a mistake of the server's, and a warning may be one.

| | pkl-lsp | pkl-ls-rs |
| --- | ---: | ---: |
| Errors | 3 | 0 |
| Warnings | 403 | 82 |
| Hints | 23 | 42 |

291 of pkl-lsp's warnings are "Expression is always 'true'". Of the 32 problems that only pkl-ls-rs reports, 28 are hints about casts, conversions and assertions that do nothing. The other four are warnings about values that may be null, or of another type, where nothing in the types rules that out.
