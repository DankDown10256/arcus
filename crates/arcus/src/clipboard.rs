//! Images for the system's clipboard. Text goes through GPUI, which on Linux can't offer an image to other apps.

use std::sync::{Mutex, PoisonError};

use arboard::{Clipboard, ImageData};

use crate::chromium::CopiedImage;

/// Kept once made: on X11 an image can only be pasted while the clipboard that offers it exists.
static CLIPBOARD: Mutex<Option<Clipboard>> = Mutex::new(None);

/// Takes a moment for a large image, so not for the interface's thread.
pub fn copy_image(image: CopiedImage) -> bool {
    let mut clipboard = CLIPBOARD.lock().unwrap_or_else(PoisonError::into_inner);
    if clipboard.is_none() {
        *clipboard = Clipboard::new().ok();
    }
    let Some(clipboard) = clipboard.as_mut() else { return false };
    let CopiedImage { width, height, pixels } = image;
    match clipboard.set_image(ImageData { width, height, bytes: pixels.into() }) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("can't copy the image: {error}");
            false
        }
    }
}
