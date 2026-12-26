//! `pkls check`: the problems of modules, as an editor shows them.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
};

use anyhow::{Result, anyhow, bail};
use clap::Args;

use super::{absolute, count, modules, position, print, shown};
use crate::{
    analysis::Analysis,
    diagnostics::{self, Severity},
    fetch::{self, Fetched},
    readers::{self, Readers},
    sync::{Cli, Synced, load_all, on_path, sync},
    syntax::{Encoding, LineIndex},
    workspace::{Found, PROJECT_FILE, Place, Settings, Workspace, discover, repositories_of},
};

#[derive(Args)]
pub struct Check {
    /// Exit with 1 for warnings and hints too, and not only for errors.
    #[arg(long)]
    strict: bool,
    /// Have `pkl` evaluate the projects and download what they depend on first, as an editor
    /// offers to. What it says is kept for the next time.
    #[arg(long)]
    sync: bool,
    /// Write problems as GitHub Actions reads them, which shows them in a pull request.
    #[arg(long)]
    annotate: bool,
    /// Modules, and directories to look for modules in.
    #[arg(default_value = ".")]
    paths: Vec<PathBuf>,
}

/// Something wrong with a module.
struct Problem {
    severity: Severity,
    /// The bytes at which it starts.
    start: usize,
    message: String,
    /// What a comment names to suppress it, which nothing does to an error.
    group: Option<&'static str>,
}

impl Check {
    /// Whether nothing is wrong that is to be reported by the exit code.
    ///
    /// # Errors
    ///
    /// If a path does not exist, or projects cannot be synced.
    pub fn run(self) -> Result<bool> {
        let paths = absolute(&self.paths)?;
        let places: Vec<_> = modules(&paths)?.into_iter().map(Place::Disk).collect();
        let folders = paths.iter().filter_map(|path| match path.is_dir() {
            true => Some(path.as_path()),
            false => path.parent(),
        });
        // A repository may have a standard library of its own, wherever in it the modules are.
        let folders = folders.flat_map(|folder| [Some(folder), repositories_of(folder).next()]);
        let folders: Vec<_> = folders.flatten().map(Path::to_owned).collect();
        let mut workspace = Workspace::default();
        workspace.set_folders(folders.clone());
        let current = std::env::current_dir().ok();
        let current = current.filter(|it| repositories_of(it).next().is_some());
        let untrusted: Vec<_> = folders.into_iter().chain(current).collect();
        workspace.set_settings(Settings {
            cli: on_path("pkl", &[]),
            known_readers: readers::installed(&untrusted),
            ..Settings::default()
        });
        let directories = places
            .iter()
            .filter_map(|it| workspace.project_directory(it));
        let directories: BTreeSet<_> = directories.collect();
        let directories: Vec<_> = directories.into_iter().collect();
        workspace.set_projects(load_all(&directories));
        if self.sync {
            sync_projects(&mut workspace, &paths)?;
        }
        report_unsynced(&workspace, directories);
        let found = problems(&mut workspace, &places);
        self.report(&workspace, &found)
    }

    fn report(&self, workspace: &Workspace, found: &[(&Path, Vec<Problem>)]) -> Result<bool> {
        let mut text = String::new();
        let mut counts = [0; 3];
        for (path, problems) in found {
            // One that cannot be read has no text, which is its problem.
            let file = workspace.known(&Place::Disk(path.to_path_buf()));
            let lines = LineIndex::new(file.map_or("", |file| file.text()));
            for problem in problems {
                counts[problem.severity as usize] += 1;
                text.push_str(&if self.annotate {
                    annotation(path, &lines, problem)
                } else {
                    line(path, &lines, problem)
                });
            }
        }
        print(&text)?;
        let [errors, warnings, hints] = counts;
        eprintln!(
            "{}, {} and {} in {}",
            count(errors, "error"),
            count(warnings, "warning"),
            count(hints, "hint"),
            count(found.len(), "module"),
        );
        Ok(errors == 0 && (!self.strict || warnings + hints == 0))
    }
}

/// The problems of some modules, once all that they need is there.
fn problems<'p>(workspace: &mut Workspace, places: &'p [Place]) -> Vec<(&'p Path, Vec<Problem>)> {
    let readers = Readers::default();
    loop {
        let found = places.iter().filter_map(|place| {
            let Place::Disk(path) = place else {
                return None;
            };
            Some((path.as_path(), problems_of(workspace, place)))
        });
        let found = found.collect();
        // What is there now may import something that is not.
        if !fetch_wanted(workspace, &readers) {
            return found;
        }
    }
}

fn problems_of(workspace: &Workspace, place: &Place) -> Vec<Problem> {
    let Some(file) = workspace.module(place) else {
        return vec![Problem {
            severity: Severity::Error,
            start: 0,
            message: "It cannot be read.".into(),
            group: None,
        }];
    };
    let analysis = Analysis::new(workspace, file);
    let found = diagnostics::check(&analysis, file);
    let mut problems: Vec<_> = found
        .into_iter()
        .map(|problem| Problem {
            severity: problem.severity,
            start: problem.range.start,
            message: problem.message,
            group: problem
                .group
                .filter(|_| problem.severity != Severity::Error)
                .map(diagnostics::Group::name),
        })
        .collect();
    problems.sort_by_key(|problem| problem.start);
    problems
}

/// Gets what was missing, and returns whether anything was.
fn fetch_wanted(workspace: &mut Workspace, readers: &Readers) -> bool {
    let wanted = workspace.take_wanted();
    let is_any = !wanted.is_empty();
    let wanted = wanted.into_iter().map(|want| {
        let command = workspace.command_for(&want);
        (want, command)
    });
    let wanted: Vec<_> = wanted.collect();
    let workers = wanted.len().min(fetch::WORKERS);
    let queue = Mutex::new(wanted);
    let next = || queue.lock().ok()?.pop();
    let work = || {
        let mut deliveries = Vec::new();
        while let Some((want, command)) = next() {
            deliveries.push(match command {
                Some(command) => match fetch::from_reader(readers, &command, want) {
                    Fetched::Here(delivery) => delivery,
                    Fetched::Late(place, late) => fetch::finish(place, late),
                },
                None => fetch::from_web(want),
            });
        }
        deliveries
    };
    let deliveries: Vec<_> = thread::scope(|scope| {
        let threads: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        let results = threads.into_iter().filter_map(|it| it.join().ok());
        results.flatten().collect()
    });
    for delivery in deliveries {
        workspace.deliver(delivery);
    }
    is_any
}

/// Asks Pkl about the projects in some paths and around them.
fn sync_projects(workspace: &mut Workspace, paths: &[PathBuf]) -> Result<()> {
    // What is learnt of a folder is kept for all of it, so all of it has to be looked at.
    let folders = paths.iter().filter_map(|path| {
        let around = workspace.project_directory(&Place::Disk(path.clone()));
        around.or_else(|| path.is_dir().then(|| path.clone()))
    });
    let folders: Vec<_> = folders.collect();
    let Found { projects, .. } = discover(&folders, &[]);
    if projects.is_empty() {
        return Ok(());
    }
    let cli = workspace.settings().cli.as_deref();
    let cli = cli.ok_or_else(|| anyhow!("there is no `pkl` on the PATH to sync projects with"))?;
    let cache = workspace.cache();
    let cache = cache.ok_or_else(|| anyhow!("there is no directory to keep packages in"))?;
    let before = workspace.projects().cloned().collect();
    let Synced { projects, errors } = sync(&Cli::new(cli), &folders, &projects, before, cache);
    if !errors.is_empty() {
        let errors: Vec<_> = errors.iter().map(ToString::to_string).collect();
        bail!("the projects cannot be synced\n{}", errors.join("\n"));
    }
    let before: Vec<_> = workspace.projects().cloned().collect();
    workspace.set_projects(before.into_iter().chain(projects));
    Ok(())
}

/// Says which projects Pkl was not asked about as they are now, since what they depend on is not
/// found then.
fn report_unsynced(workspace: &Workspace, mut directories: Vec<PathBuf>) {
    directories.retain(|directory| {
        let text = fs::read_to_string(directory.join(PROJECT_FILE)).unwrap_or_default();
        let project = workspace.project(directory);
        project.is_none_or(|project| project.text != text)
    });
    let unsynced = match directories.as_slice() {
        [] => return,
        [directory] => format!("{} is", shown(&directory.join(PROJECT_FILE))),
        _ => format!("{} are", count(directories.len(), "project")),
    };
    eprintln!("{unsynced} not synced, so dependencies may not be found: `--sync` does that");
}

fn name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Hint => "hint",
    }
}

fn line(path: &Path, lines: &LineIndex, problem: &Problem) -> String {
    let position = position(path, lines, problem.start);
    let message = problem.message.trim_end().replace('\n', "\n  ");
    let group = problem.group.map(|group| format!(" [{group}]"));
    let group = group.unwrap_or_default();
    format!("{position}: {}: {message}{group}\n", name(problem.severity))
}

/// A workflow command, in which what would end a part of it is encoded.
fn annotation(path: &Path, lines: &LineIndex, problem: &Problem) -> String {
    let encode = |text: &str| {
        text.replace('%', "%25")
            .replace('\r', "%0D")
            .replace('\n', "%0A")
    };
    // They are read from the root of the repository, wherever the command runs.
    let root = std::env::var_os("GITHUB_WORKSPACE").and_then(|it| fs::canonicalize(it).ok());
    let real = path.canonicalize().ok();
    let from_root = real.as_deref().zip(root.as_deref());
    let from_root = from_root.and_then(|(path, root)| path.strip_prefix(root).ok());
    let file = from_root.map_or_else(|| shown(path), |path| path.display().to_string());
    let file = encode(&file).replace(':', "%3A").replace(',', "%2C");
    let position = lines.position(problem.start, Encoding::Utf32);
    let kind = match problem.severity {
        Severity::Hint => "notice",
        severity => name(severity),
    };
    format!(
        "::{kind} file={file},line={},col={}::{}\n",
        position.line + 1,
        position.character + 1,
        encode(problem.message.trim_end())
    )
}
