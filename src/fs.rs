//! The project's files, behind a trait so that tests can run without a disk.
//!
//! Every path is relative to the project root and uses `/` as its separator. The empty path
//! is the root itself.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::PathBuf;

/// How many temporary names a write tries before giving up.
const STAGING_ATTEMPTS: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
}

pub trait FileSystem {
    /// What is at `path`, without following a symbolic link. `None` if nothing is.
    fn kind(&self, path: &str) -> io::Result<Option<EntryKind>>;

    /// The names in a directory, in no particular order.
    fn list(&self, directory: &str) -> io::Result<Vec<String>>;

    fn read(&self, path: &str) -> io::Result<Vec<u8>>;

    /// Replaces the file in one step where the platform allows it, creating its directories.
    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()>;

    fn remove(&self, path: &str) -> io::Result<()>;

    /// Removes a directory that has nothing in it, and fails for any other.
    fn remove_directory(&self, path: &str) -> io::Result<()>;
}

pub fn join(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    }
}

pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(directory, _)| directory)
}

/// Why a path cannot be written, if one of the directories on the way is a symbolic link or
/// a file, or if the path itself is a link or a directory.
pub fn obstacle(fs: &dyn FileSystem, path: &str) -> Option<String> {
    let mut current = String::new();
    let segments: Vec<&str> = path.split('/').collect();
    for (index, segment) in segments.iter().enumerate() {
        current = join(&current, segment);
        let last = index + 1 == segments.len();
        match fs.kind(&current) {
            Ok(Some(EntryKind::Symlink)) => {
                return Some(format!(
                    "`{current}` is a symbolic link, and Frit does not write through them"
                ))
            }
            Ok(Some(EntryKind::File)) if !last => {
                return Some(format!("`{current}` is a file, not a directory"))
            }
            Ok(Some(EntryKind::Directory)) if last => {
                return Some(format!("`{current}` is a directory"))
            }
            Ok(_) => {}
            Err(error) => return Some(format!("cannot inspect `{current}`: {error}")),
        }
    }
    None
}

pub struct DiskFileSystem {
    root: PathBuf,
}

impl DiskFileSystem {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn resolve(&self, path: &str) -> PathBuf {
        let mut resolved = self.root.clone();
        resolved.extend(path.split('/').filter(|segment| !segment.is_empty()));
        resolved
    }
}

impl FileSystem for DiskFileSystem {
    fn kind(&self, path: &str) -> io::Result<Option<EntryKind>> {
        match std::fs::symlink_metadata(self.resolve(path)) {
            Ok(metadata) => {
                let file_type = metadata.file_type();
                Ok(Some(if file_type.is_symlink() {
                    EntryKind::Symlink
                } else if file_type.is_dir() {
                    EntryKind::Directory
                } else {
                    EntryKind::File
                }))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn list(&self, directory: &str) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(self.resolve(directory))? {
            // A name that is not Unicode cannot be written in a schema or a configuration,
            // so it only has to show that the directory is not empty.
            names.push(entry?.file_name().to_string_lossy().into_owned());
        }
        Ok(names)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        std::fs::read(self.resolve(path))
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        let target = self.resolve(path);
        let directory = target
            .parent()
            .ok_or_else(|| io::Error::other("the path has no directory"))?;
        std::fs::create_dir_all(directory)?;

        // Written beside the target so that the rename stays on one filesystem. The file
        // must be new: a name left by an interrupted build, or a link put there, is not
        // this build's to write through or to delete.
        let (staged, mut file) = (0..STAGING_ATTEMPTS)
            .find_map(|attempt| {
                let mut name = target.clone().into_os_string();
                name.push(format!(".frit-{}-{attempt}.tmp", std::process::id()));
                let staged = PathBuf::from(name);
                match OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&staged)
                {
                    Ok(file) => Some(Ok((staged, file))),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => None,
                    Err(error) => Some(Err(error)),
                }
            })
            .unwrap_or_else(|| Err(io::Error::other("no temporary file name is free")))?;
        let result = file
            .write_all(contents)
            .and_then(|()| std::fs::rename(&staged, &target));
        if result.is_err() {
            let _ = std::fs::remove_file(&staged);
        }
        result
    }

    fn remove(&self, path: &str) -> io::Result<()> {
        std::fs::remove_file(self.resolve(path))
    }

    fn remove_directory(&self, path: &str) -> io::Result<()> {
        std::fs::remove_dir(self.resolve(path))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MemoryEntry {
    File(Vec<u8>),
    Symlink,
    Directory,
}

/// A file system held in memory. A directory that had something inside it stays when that is
/// gone, as it does on a disk.
#[derive(Default)]
pub struct MemoryFileSystem {
    entries: RefCell<BTreeMap<String, MemoryEntry>>,
    writes: RefCell<Vec<String>>,
}

impl MemoryFileSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(self, path: &str, contents: &str) -> Self {
        self.entries.borrow_mut().insert(
            path.to_owned(),
            MemoryEntry::File(contents.as_bytes().to_vec()),
        );
        self
    }

    pub fn with_bytes(self, path: &str, contents: &[u8]) -> Self {
        self.entries
            .borrow_mut()
            .insert(path.to_owned(), MemoryEntry::File(contents.to_vec()));
        self
    }

    pub fn with_symlink(self, path: &str) -> Self {
        self.entries
            .borrow_mut()
            .insert(path.to_owned(), MemoryEntry::Symlink);
        self
    }

    pub fn text(&self, path: &str) -> Option<String> {
        match self.entries.borrow().get(path) {
            Some(MemoryEntry::File(contents)) => String::from_utf8(contents.clone()).ok(),
            _ => None,
        }
    }

    /// Every file and link, in byte order.
    pub fn paths(&self) -> Vec<String> {
        self.entries
            .borrow()
            .iter()
            .filter(|(_, entry)| **entry != MemoryEntry::Directory)
            .map(|(path, _)| path.clone())
            .collect()
    }

    /// The paths written or removed since the last call, in order.
    pub fn take_writes(&self) -> Vec<String> {
        std::mem::take(&mut self.writes.borrow_mut())
    }

    fn is_directory(&self, path: &str) -> bool {
        let prefix = format!("{path}/");
        path.is_empty()
            || self.entries.borrow().get(path) == Some(&MemoryEntry::Directory)
            || self
                .entries
                .borrow()
                .keys()
                .any(|entry| entry.starts_with(&prefix))
    }
}

fn not_found(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("{path} does not exist"))
}

impl FileSystem for MemoryFileSystem {
    fn kind(&self, path: &str) -> io::Result<Option<EntryKind>> {
        Ok(match self.entries.borrow().get(path) {
            Some(MemoryEntry::File(_)) => Some(EntryKind::File),
            Some(MemoryEntry::Symlink) => Some(EntryKind::Symlink),
            Some(MemoryEntry::Directory) => Some(EntryKind::Directory),
            None if self.is_directory(path) => Some(EntryKind::Directory),
            None => None,
        })
    }

    fn list(&self, directory: &str) -> io::Result<Vec<String>> {
        if !self.is_directory(directory) {
            return Err(not_found(directory));
        }
        let prefix = if directory.is_empty() {
            String::new()
        } else {
            format!("{directory}/")
        };
        let names: BTreeSet<String> = self
            .entries
            .borrow()
            .keys()
            .filter_map(|entry| entry.strip_prefix(&prefix))
            .map(|rest| rest.split('/').next().unwrap_or(rest).to_owned())
            .collect();
        Ok(names.into_iter().collect())
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        match self.entries.borrow().get(path) {
            Some(MemoryEntry::File(contents)) => Ok(contents.clone()),
            _ => Err(not_found(path)),
        }
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.entries
            .borrow_mut()
            .insert(path.to_owned(), MemoryEntry::File(contents.to_vec()));
        self.writes.borrow_mut().push(path.to_owned());
        Ok(())
    }

    fn remove(&self, path: &str) -> io::Result<()> {
        match self.entries.borrow_mut().remove(path) {
            Some(_) => {}
            None => return Err(not_found(path)),
        }
        let mut directory = parent(path);
        while !directory.is_empty() {
            self.entries
                .borrow_mut()
                .insert(directory.to_owned(), MemoryEntry::Directory);
            directory = parent(directory);
        }
        self.writes.borrow_mut().push(path.to_owned());
        Ok(())
    }

    fn remove_directory(&self, path: &str) -> io::Result<()> {
        if !self.list(path)?.is_empty() {
            return Err(io::Error::other(format!("{path} is not empty")));
        }
        self.entries.borrow_mut().remove(path);
        self.writes.borrow_mut().push(path.to_owned());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_lists_one_level() {
        let fs = MemoryFileSystem::new()
            .with("a/b/c.frit", "")
            .with("a/b/d.frit", "")
            .with("a/e.frit", "")
            .with("f.frit", "");
        assert_eq!(fs.list("").unwrap(), ["a", "f.frit"]);
        assert_eq!(fs.list("a").unwrap(), ["b", "e.frit"]);
        assert_eq!(fs.kind("a/b").unwrap(), Some(EntryKind::Directory));
        assert_eq!(fs.kind("a/x").unwrap(), None);
        assert!(fs.list("a/x").is_err());
    }

    #[test]
    fn memory_keeps_a_directory_that_was_emptied() {
        let fs = MemoryFileSystem::new().with("a/b/c", "").with("a/b-d", "");
        assert!(fs.remove_directory("a/b").is_err());
        fs.remove("a/b/c").unwrap();
        assert_eq!(fs.kind("a/b").unwrap(), Some(EntryKind::Directory));
        assert_eq!(fs.list("a").unwrap(), ["b", "b-d"]);
        assert_eq!(fs.paths(), ["a/b-d"]);
        fs.remove_directory("a/b").unwrap();
        assert_eq!(fs.kind("a/b").unwrap(), None);
    }

    #[test]
    fn paths_join_and_split() {
        assert_eq!(join("", "a"), "a");
        assert_eq!(join("a/b", "c"), "a/b/c");
        assert_eq!(parent("a/b/c"), "a/b");
        assert_eq!(parent("c"), "");
    }
}
