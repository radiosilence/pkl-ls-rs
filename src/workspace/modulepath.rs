//! The module path: directories and archives that are laid over each other.

use std::rc::Rc;

use super::{Place, Project, Workspace, normalize_path};

impl Workspace {
    pub(super) fn modulepath_of(&self, place: &Place) -> Rc<[Place]> {
        self.modulepath(self.project_of(place))
    }

    /// The roots that `modulepath:` URIs are looked up in, in order.
    pub fn modulepath(&self, project: Option<&Project>) -> Rc<[Place]> {
        let key = project.map(|project| project.directory.clone());
        if let Some(roots) = self.modulepaths.borrow().get(&key) {
            return roots.clone();
        }
        let own = project.and_then(|project| {
            let settings = project.metadata.evaluator_settings.as_ref()?;
            let paths = settings.module_path.as_ref()?.iter();
            Some(
                paths
                    .map(|path| project.directory.join(path))
                    .collect::<Vec<_>>(),
            )
        });
        let paths = own
            .into_iter()
            .flatten()
            .chain(self.settings.modulepath.iter().cloned())
            .collect::<Vec<_>>();
        // What is yet to be built may turn out to be either.
        let is_settled = paths.iter().all(|path| path.exists());
        let roots: Rc<[Place]> = paths
            .into_iter()
            .map(|path| {
                if path.is_file() && self.archive(&path).is_some() {
                    Place::Archive {
                        archive: path.into(),
                        entry: String::new(),
                    }
                } else {
                    Place::disk(&path)
                }
            })
            .collect();
        if is_settled {
            self.modulepaths.borrow_mut().insert(key, roots.clone());
        }
        roots
    }

    /// The path of something from the root of the module path that it is in.
    pub(super) fn path_on_modulepath(&self, place: &Place) -> Option<String> {
        let roots = match place {
            Place::Disk(_) | Place::Archive { .. } => self.modulepath_of(place),
            _ => return None,
        };
        roots.iter().find_map(|root| match (root, place) {
            _ if root == place => Some(String::new()),
            (Place::Disk(root), Place::Disk(path)) => {
                Some(path.strip_prefix(root).ok()?.to_str()?.replace('\\', "/"))
            }
            (Place::Archive { archive: root, .. }, Place::Archive { archive, entry }) => {
                (root == archive).then(|| entry.clone())
            }
            _ => None,
        })
    }

    pub fn is_on_modulepath(&self, place: &Place) -> bool {
        self.path_on_modulepath(place).is_some()
    }

    pub fn resolve_on_modulepath(&self, path: &str, project: Option<&Project>) -> Option<Place> {
        // No number of `..` leads out of the module path.
        let path = normalize_path(&format!("/{}", path.trim_start_matches('/')));
        let path = path.trim_start_matches('/');
        let roots = self.modulepath(project);
        roots
            .iter()
            .filter_map(|root| root.join(path))
            .find(|place| self.exists(place))
    }
}
