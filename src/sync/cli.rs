//! Pkl's own command, for what only an evaluator can tell.

use std::{
    env,
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
};

use serde::Deserialize;
use thiserror::Error;

use crate::workspace::{PackageUri, ProjectMetadata};

/// How many seconds Pkl may evaluate a file for, as some would never end.
const TIMEOUT: &str = "60";

/// Evaluates to what [`Described`] has. Of the settings it names those that are needed, as
/// there are some that cannot be JSON.
const METADATA: &str = r#"
let (settings = (it) -> if (it == null) null else new Dynamic {
  modulePath = it.getPropertyOrNull("modulePath")
  externalModuleReaders = it.getPropertyOrNull("externalModuleReaders")
  externalResourceReaders = it.getPropertyOrNull("externalResourceReaders")
})
new JsonRenderer { omitNullProperties = false }.renderValue(new Dynamic {
  file = import("pkl:reflect").Module(module).uri
  packageName = module.package?.name
  packageUri = module.package?.uri
  declaredDependencies = module.dependencies.toMap().mapValues((_, it) ->
    if (it is RemoteDependency) it.uri else it.package.uri
  )
  evaluatorSettings = settings.apply(module.evaluatorSettings)
  resolvedEvaluatorSettings =
    settings.apply(module.getPropertyOrNull("resolvedEvaluatorSettings"))
})
"#;

/// A project, and the URI of the file it is in.
#[derive(Debug, Deserialize)]
pub struct Described {
    pub file: String,
    #[serde(flatten)]
    pub metadata: ProjectMetadata,
}

#[derive(Debug, Error)]
pub enum CliError {
    #[error("Could not run `{}`: {source}", path.display())]
    Start { path: PathBuf, source: io::Error },
    #[error("`pkl {command}` failed ({status}).\n{}", stderr.trim())]
    Failed {
        command: &'static str,
        status: ExitStatus,
        stderr: String,
    },
    #[error("Pkl described its projects in a way that cannot be read: {0}")]
    Answer(#[from] serde_json::Error),
}

#[derive(Clone, Debug)]
pub struct Cli {
    path: PathBuf,
}

impl Cli {
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
        }
    }

    fn run<S: AsRef<OsStr>>(
        &self,
        command: &'static str,
        arguments: impl IntoIterator<Item = S>,
    ) -> Result<String, CliError> {
        tracing::debug!(command, "running pkl");
        let output = Command::new(&self.path)
            .args(command.split(' '))
            .args(["--timeout", TIMEOUT])
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .map_err(|source| CliError::Start {
                path: self.path.clone(),
                source,
            })?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        Err(CliError::Failed {
            command,
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    /// Writes down which versions the dependencies of some projects come to.
    pub fn resolve(&self, directories: &[PathBuf]) -> Result<(), CliError> {
        self.run("project resolve", directories).map(drop)
    }

    /// Evaluates `PklProject` files, in an order that is Pkl's own.
    pub fn describe(&self, files: &[PathBuf]) -> Result<Vec<Described>, CliError> {
        let options = ["-x", METADATA, "--module-output-separator", ","].map(OsStr::new);
        let files = files.iter().map(|file| file.as_os_str());
        let answer = self.run("eval", options.into_iter().chain(files))?;
        Ok(serde_json::from_str(&format!("[{answer}]"))?)
    }

    /// Downloads packages to a cache, without what they depend on.
    pub fn download(&self, packages: &[PackageUri], cache: &Path) -> Result<(), CliError> {
        let options = [
            "--no-transitive".as_ref(),
            "--cache-dir".as_ref(),
            cache.as_os_str(),
        ];
        let packages: Vec<_> = packages.iter().map(PackageUri::with_checksum).collect();
        let packages = packages.iter().map(OsStr::new);
        self.run("download-package", options.into_iter().chain(packages))
            .map(drop)
    }
}

/// The program that a shell would run for a command. A directory that is not absolute is left
/// out, since a program in it could belong to the repository that is open, and so are those in
/// the folders in `without`.
pub fn on_path(command: &str, without: &[PathBuf]) -> Option<PathBuf> {
    // Either may be written with a link in it.
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let without: Vec<_> = without.iter().map(|folder| real(folder)).collect();
    let name = format!("{command}{}", env::consts::EXE_SUFFIX);
    env::split_paths(&env::var_os("PATH")?)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(&name))
        .find(|path| {
            // A link in a folder is the folder's, wherever it leads.
            let places = [path.parent().map(real), Some(real(path))];
            is_executable(path)
                && !places
                    .iter()
                    .flatten()
                    .any(|place| without.iter().any(|folder| place.starts_with(folder)))
        })
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}
