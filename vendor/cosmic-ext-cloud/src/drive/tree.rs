//! The listing: the whole tree below the app's folder.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::json;

use super::calls::{File, older};
use super::{Drive, date, join};
use crate::remote::{Entry, Error, Result, is_synced};

/// How far up a file's folders are followed.
const DEEPEST: usize = 100;

fn oldest_first(files: &mut [File]) {
    files.sort_by(older);
}

/// `name`, or the first of `stem (2).ext`, `stem (3).ext` that is not in `used`.
fn free_name(name: &str, used: &BTreeSet<String>) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    (2..)
        .map(|n| format!("{stem} ({n}){ext}"))
        .find(|c| !used.contains(c))
        .unwrap_or_default()
}

impl Drive {
    /// The whole tree below the sync folder, giving files that share a path names of their own.
    pub(super) fn tree(&mut self) -> Result<(BTreeMap<String, Entry>, Vec<String>)> {
        let Some(root) = self.client.folder(false)? else {
            return Err(Error::NotFound);
        };
        let mut all = self.client.search("trashed = false")?;
        oldest_first(&mut all);
        let mut inside: HashMap<String, Vec<File>> = HashMap::new();
        for f in all {
            inside.entry(f.parent.clone()).or_default().push(f);
        }
        self.dates.clear();
        let mut files = BTreeMap::new();
        let mut unlisted = Vec::new();
        let mut ids_now = HashMap::new();
        let mut dirs = HashMap::new();
        let mut queue = vec![(String::new(), vec![root])];
        while let Some((dir, ids)) = queue.pop() {
            for id in &ids {
                dirs.insert(id.clone(), dir.clone());
            }
            let mut kids: Vec<File> = ids
                .iter()
                .flat_map(|id| inside.remove(id).unwrap_or_default())
                .filter(|f| f.is_folder() || f.is_content())
                .collect();
            oldest_first(&mut kids);
            for f in kids.iter_mut().filter(|f| f.name.contains('/')) {
                let name = f.name.replace('/', "-");
                self.change(&f.id, "", &json!({ "name": name }))?;
                f.name = name;
            }
            let mut used: BTreeSet<String> = kids.iter().map(|f| f.name.clone()).collect();
            let mut taken = BTreeSet::new();
            let mut folders: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for f in kids {
                let mut path = join(&dir, &f.name);
                if f.is_folder() {
                    if is_synced(&path) {
                        folders.entry(path).or_default().push(f.id);
                    }
                    continue;
                }
                if !(self.app.takes)(&path) {
                    continue;
                }
                if !taken.insert(f.name.clone()) {
                    let name = free_name(&f.name, &used);
                    match self.change(&f.id, "", &json!({ "name": name })) {
                        Ok(_) => {}
                        Err(e @ (Error::Offline(_) | Error::Auth)) => return Err(e),
                        Err(_) => {
                            unlisted.push(path);
                            continue;
                        }
                    }
                    path = join(&dir, &name);
                    used.insert(name.clone());
                    taken.insert(name);
                }
                if f.md5.is_empty() {
                    unlisted.push(path);
                    continue;
                }
                self.dates.insert(f.id.clone(), (f.md5.clone(), date(&f)));
                ids_now.insert(path.clone(), f.id);
                files.insert(
                    path,
                    Entry {
                        etag: f.md5,
                        size: f.size,
                    },
                );
            }
            queue.extend(folders);
        }
        self.ask_for_missing(&dirs, &mut files, &mut unlisted, &mut ids_now)?;
        self.ids = ids_now;
        // A path that could not be told apart is neither listed nor taken as gone.
        for p in &unlisted {
            files.remove(p);
        }
        Ok((files, unlisted))
    }

    /// A listing can leave a file out, so each known file it lacks is asked for by its id: it is
    /// gone only when Drive says it is not there, is trashed or is outside the sync folder.
    /// `dirs` holds the listed folders by id.
    fn ask_for_missing(
        &mut self,
        dirs: &HashMap<String, String>,
        files: &mut BTreeMap<String, Entry>,
        unlisted: &mut Vec<String>,
        ids_now: &mut HashMap<String, String>,
    ) -> Result<()> {
        let listed: BTreeSet<&String> = ids_now.values().collect();
        let missing: Vec<(String, String)> = self
            .ids
            .iter()
            .filter(|(path, id)| (self.app.takes)(path) && !listed.contains(id))
            .map(|(path, id)| (path.clone(), id.clone()))
            .collect();
        // The hidden files are not listed: their ids stay.
        for (path, id) in &self.ids {
            if !(self.app.takes)(path) {
                ids_now.insert(path.clone(), id.clone());
            }
        }
        for (was, id) in missing {
            let found = self.meta(&id).and_then(|f| {
                if f.trashed {
                    return Ok(None);
                }
                let dir = self.dir_of(&f.parent, dirs)?;
                Ok(dir.map(|dir| (join(&dir, &f.name), f)))
            });
            match found {
                Ok(Some((path, f))) if (self.app.takes)(&path) => {
                    if files.contains_key(&path) || f.md5.is_empty() {
                        unlisted.push(path.clone());
                    } else {
                        let entry = Entry {
                            etag: f.md5,
                            size: f.size,
                        };
                        files.insert(path.clone(), entry);
                    }
                    ids_now.insert(path, id);
                }
                Ok(_) | Err(Error::NotFound) => {}
                Err(e @ (Error::Offline(_) | Error::Auth)) => return Err(e),
                Err(_) => {
                    unlisted.push(was.clone());
                    ids_now.insert(was, id);
                }
            }
        }
        for p in unlisted.iter() {
            files.remove(p);
        }
        Ok(())
    }

    /// The path of the folder `id` below the sync folder, `None` when it is not below it or is
    /// trashed. A folder the listing left out is followed upwards.
    fn dir_of(&mut self, id: &str, dirs: &HashMap<String, String>) -> Result<Option<String>> {
        let mut id = id.to_string();
        let mut names: Vec<String> = Vec::new();
        for _ in 0..DEEPEST {
            if let Some(dir) = dirs.get(&id) {
                let below = names.iter().rev().fold(dir.clone(), |d, n| join(&d, n));
                return Ok(Some(below));
            }
            if id.is_empty() {
                return Ok(None);
            }
            match self.meta(&id) {
                Ok(f) if f.is_folder() && !f.trashed => {
                    names.push(f.name);
                    id = f.parent;
                }
                Ok(_) | Err(Error::NotFound) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }
}
