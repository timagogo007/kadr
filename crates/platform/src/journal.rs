use crate::{PlatformError, Result};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// A journal has one writer, including across GUI and CLI invocations. A caller
/// holds the mutation lock for the whole read/prepare/mutate/finish cycle.
/// An append error may mean the entry was published but not synced.
pub trait JournalStore {
    fn records(&self) -> Result<Vec<Vec<u8>>>;
    /// Preserve enough space for this prepare/finish pair and a future undo
    /// for every active intent, including the one this apply may add.
    fn reserve_transaction(&self, _sequence: usize, _future_undo: usize) -> Result<()> {
        Ok(())
    }
    fn append(&mut self, sequence: usize, record: &[u8]) -> Result<()>;
}

/// Each file is one immutable record. Renaming a synced temporary file makes a
/// complete entry visible all at once, without rewriting the rest of the log.
/// The caller must provide an already secured, private directory on Windows.
#[derive(Debug)]
pub struct FileJournal {
    dir: PathBuf,
}

impl FileJournal {
    pub fn open(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref();
        if !dir.is_dir() {
            return Err(PlatformError::Unavailable);
        }
        Ok(Self {
            dir: dir.to_owned(),
        })
    }

    fn paths(&self) -> Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(&self.dir).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            let name = entry.file_name();
            if let Some(stem) = name.to_str().and_then(|s| s.strip_suffix(".json")) {
                let sequence: usize = stem.parse().map_err(|_| PlatformError::SequenceConflict)?;
                if name != format!("{sequence:020}.json").as_str()
                    || !entry.file_type().map_err(io_error)?.is_file()
                {
                    return Err(PlatformError::SequenceConflict);
                }
                paths.push((sequence, entry.path()));
            }
        }
        paths.sort_unstable_by_key(|(seq, _)| *seq);
        paths
            .into_iter()
            .enumerate()
            .map(|(i, (seq, path))| {
                if seq == i {
                    Ok(path)
                } else {
                    Err(PlatformError::SequenceConflict)
                }
            })
            .collect()
    }

    #[cfg(unix)]
    fn sync_directory(&self) -> Result<()> {
        fs::File::open(&self.dir)
            .and_then(|dir| dir.sync_all())
            .map_err(io_error)
    }

    #[cfg(not(unix))]
    fn sync_directory(&self) -> Result<()> {
        // The Windows persistence/ACL backend must provide the required
        // directory-entry durability before real mutations are enabled.
        Ok(())
    }
}

impl JournalStore for FileJournal {
    fn records(&self) -> Result<Vec<Vec<u8>>> {
        self.paths()?
            .into_iter()
            .map(|path| fs::read(path).map_err(io_error))
            .collect()
    }

    fn append(&mut self, sequence: usize, record: &[u8]) -> Result<()> {
        if sequence != self.paths()?.len() {
            return Err(PlatformError::SequenceConflict);
        }
        let target = self.dir.join(format!("{sequence:020}.json"));
        let mut tmp = tempfile::NamedTempFile::new_in(&self.dir).map_err(io_error)?;
        tmp.write_all(record).map_err(io_error)?;
        tmp.as_file().sync_all().map_err(io_error)?;
        tmp.persist_noclobber(target)
            .map_err(|error| io_error(error.error))?;
        self.sync_directory()
    }
}

fn io_error(error: std::io::Error) -> PlatformError {
    PlatformError::Io(error.kind().to_string())
}
