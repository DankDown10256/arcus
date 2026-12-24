use std::{cell::RefCell, collections::HashMap, fs, path::PathBuf, sync::Arc};

use gpui::{Image, ImageFormat};

/// Site icons by host, kept on disk so a tab that isn't loaded has its icon after a relaunch.
pub struct Favicons {
    /// None keeps them in memory only.
    folder: Option<PathBuf>,
    /// None is a host known to have no file.
    known: RefCell<HashMap<String, Option<Arc<Image>>>>,
}

impl Favicons {
    pub fn new(folder: Option<PathBuf>) -> Self {
        Favicons { folder, known: RefCell::default() }
    }

    fn path(&self, host: &str) -> Option<PathBuf> {
        let name: String = host.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' }).collect();
        Some(self.folder.as_ref()?.join(format!("{name}.png")))
    }

    pub fn get(&self, host: &str) -> Option<Arc<Image>> {
        if let Some(icon) = self.known.borrow().get(host) {
            return icon.clone();
        }
        let icon = self.path(host).and_then(|path| fs::read(path).ok()).map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png)));
        self.known.borrow_mut().insert(host.to_owned(), icon.clone());
        icon
    }

    pub fn put(&self, host: &str, png: Vec<u8>) {
        if let (Some(folder), Some(path)) = (&self.folder, self.path(host))
            && let Err(error) = fs::create_dir_all(folder).and_then(|()| fs::write(path, &png))
        {
            eprintln!("can't save the icon of {host}: {error}");
        }
        self.known.borrow_mut().insert(host.to_owned(), Some(Arc::new(Image::from_bytes(ImageFormat::Png, png))));
    }
}
