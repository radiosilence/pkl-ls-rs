//! Compiles the vendored tree-sitter grammar.

fn main() {
    cc::Build::new()
        .std("c11")
        .include("grammar")
        .files(["grammar/parser.c", "grammar/scanner.c"])
        // The generated tables are large; unoptimised they dominate a debug build's run time.
        .opt_level(2)
        .warnings(false)
        .compile("tree-sitter-pkl");
    println!("cargo:rerun-if-changed=grammar");
}
