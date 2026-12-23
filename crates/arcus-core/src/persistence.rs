use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Serialize, de::DeserializeOwned};

/// One JSON file. Writes are atomic and the version before stays beside it as `<name>.bak`.
#[derive(Clone, Debug)]
pub struct JsonFile {
    path: PathBuf,
}

impl JsonFile {
    pub fn new(folder: &Path, name: &str) -> Self {
        JsonFile { path: folder.join(name) }
    }

    fn beside(&self, suffix: &str) -> PathBuf {
        let mut name = OsString::from(self.path.as_os_str());
        name.push(suffix);
        PathBuf::from(name)
    }

    /// None when there is no file yet. A file that can't be parsed is set aside as `.corrupt` and the backup
    /// is tried. A file that can't be read at all is an error: starting fresh would then save over it.
    pub fn load<T: DeserializeOwned>(&self) -> io::Result<Option<T>> {
        let Some(bytes) = read_if_present(&self.path)? else { return Ok(None) };
        match serde_json::from_slice(&bytes) {
            Ok(value) => Ok(Some(value)),
            Err(error) => {
                eprintln!("{} can't be parsed, set aside as .corrupt: {error}", self.path.display());
                fs::rename(&self.path, self.beside(".corrupt"))?;
                let backup = read_if_present(&self.beside(".bak"))?;
                Ok(backup.and_then(|bytes| serde_json::from_slice(&bytes).ok()))
            }
        }
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    /// Takes the file away, under a name that is free, for a new one to start. Its backup goes with it.
    pub fn set_aside(&self) -> io::Result<()> {
        let name = format!(".old-{}", crate::Id::new());
        fs::rename(&self.path, self.beside(&name))?;
        let backup = self.beside(".bak");
        if backup.exists() {
            fs::rename(backup, self.beside(&format!("{name}.bak")))?;
        }
        Ok(())
    }

    pub fn save<T: Serialize>(&self, value: &T) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(value)?;
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let temporary = self.beside(".tmp");
        let mut file = File::create(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        if self.path.exists() {
            fs::copy(&self.path, self.beside(".bak"))?;
        }
        fs::rename(&temporary, &self.path)
    }
}

fn read_if_present(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("arcus-core-{}", crate::Id::new()));
            fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saves_and_loads() {
        let folder = Folder::new();
        let file = JsonFile::new(&folder.0, "a.json");
        assert_eq!(file.load::<Vec<i32>>().unwrap(), None);
        file.save(&vec![1]).unwrap();
        file.save(&vec![2]).unwrap();
        assert_eq!(file.load::<Vec<i32>>().unwrap(), Some(vec![2]));
        assert!(!folder.0.join("a.json.tmp").exists());
    }

    #[test]
    fn a_broken_file_is_kept_and_the_backup_used() {
        let folder = Folder::new();
        let file = JsonFile::new(&folder.0, "a.json");
        file.save(&vec![1]).unwrap();
        file.save(&vec![2]).unwrap();
        fs::write(folder.0.join("a.json"), "[2").unwrap();
        assert_eq!(file.load::<Vec<i32>>().unwrap(), Some(vec![1]));
        assert_eq!(fs::read_to_string(folder.0.join("a.json.corrupt")).unwrap(), "[2");
    }
}
