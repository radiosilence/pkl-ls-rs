# Deviations from pkl-lsp

`tests/snippets` holds pkl-lsp's own tests, unchanged. A file here replaces the expected output of the snippet with the same path, where this server answers differently on purpose. A test checks that each one still differs from upstream's.

- `diagnostics/modifiers/conflictingModifiers.txt`: pkl-lsp reports a module's conflicting modifiers twice, once for the module's header and once for the clause inside it. They are reported once here.
- `diagnostics/typecheck/constraints.txt`: pkl-lsp prints a failed condition from its own representation, which adds parentheses. It is shown as it is written here.
