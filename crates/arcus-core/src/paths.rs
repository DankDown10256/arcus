use std::{env, path::PathBuf};

/// Where Arcus keeps its files: `$XDG_DATA_HOME/arcus` on Linux, `%APPDATA%\arcus` on Windows.
#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Paths {
    /// ARCUS_DATA_DIR picks another folder, for a second Arcus beside the first.
    pub fn from_environment() -> Option<Self> {
        if let Some(custom) = env::var_os("ARCUS_DATA_DIR").filter(|value| !value.is_empty()) {
            let data = std::path::absolute(PathBuf::from(custom)).ok()?;
            return Some(Paths { cache: data.join("Cache"), data });
        }
        Some(Paths { data: dirs::data_dir()?.join("arcus"), cache: dirs::cache_dir()?.join("arcus") })
    }
}
