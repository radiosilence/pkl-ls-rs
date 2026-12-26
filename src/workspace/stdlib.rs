//! Pkl's standard library, which is part of the binary.

macro_rules! modules {
    ($($name:literal)*) => {
        /// The name of each module, and its text.
        const MODULES: &[(&str, &str)] = &[
            $(($name, include_str!(concat!("../../stdlib/", $name, ".pkl"))),)*
        ];
    };
}

modules! {
    "Benchmark" "Command" "DocPackageInfo" "DocsiteInfo" "EvaluatorSettings" "Project" "analyze"
    "base" "json" "jsonnet" "math" "net" "pklbinary" "platform" "protobuf" "ref" "reflect"
    "release" "semver" "settings" "shell" "syntax" "test" "xml" "yaml"
}

pub fn text(name: &str) -> Option<&'static str> {
    MODULES
        .iter()
        .find(|(module, _)| *module == name)
        .map(|(_, text)| *text)
}

pub fn names() -> impl Iterator<Item = &'static str> {
    MODULES.iter().map(|(name, _)| *name)
}

#[cfg(test)]
mod tests {
    use std::fs;

    #[test]
    fn every_module_is_included() {
        let mut files: Vec<_> = fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/stdlib"))
            .unwrap()
            .filter_map(|file| {
                file.unwrap()
                    .file_name()
                    .to_str()?
                    .strip_suffix(".pkl")
                    .map(str::to_owned)
            })
            .collect();
        files.sort();
        assert_eq!(super::names().collect::<Vec<_>>(), files);
    }
}
