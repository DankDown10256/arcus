//! The system's keyring, for the one key that encrypts the passwords. On Windows it is the Credential Manager.

use gpui::{App, Result, Task};

/// On Linux not through GPUI, which gives everything it keeps the name of another app. In a list of keys that someone
/// may tidy up, this one has to say what it is.
#[cfg(target_os = "linux")]
mod system {
    use super::*;

    const LABEL: &str = "Arcus passwords";
    const ATTRIBUTES: [(&str, &str); 2] = [("application", "arcus"), ("kind", "passwords-key")];

    async fn unlocked() -> Result<oo7::Keyring> {
        let keyring = oo7::Keyring::new().await?;
        // Asks for its password if it is locked.
        keyring.unlock().await?;
        Ok(keyring)
    }

    pub fn read(cx: &App) -> Task<Result<Option<Vec<u8>>>> {
        cx.background_executor().spawn(async {
            let Some(item) = unlocked().await?.search_items(&ATTRIBUTES.to_vec()).await?.into_iter().next() else { return Ok(None) };
            item.unlock().await?;
            Ok(Some(item.secret().await?.to_vec()))
        })
    }

    pub fn write(key: Vec<u8>, cx: &App) -> Task<Result<()>> {
        cx.background_executor().spawn(async move {
            unlocked().await?.create_item(LABEL, &ATTRIBUTES.to_vec(), key, true).await?;
            Ok(())
        })
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    use super::*;

    const NAME: &str = "Arcus passwords";

    pub fn read(cx: &App) -> Task<Result<Option<Vec<u8>>>> {
        let reading = cx.read_credentials(NAME);
        cx.background_executor().spawn(async { Ok(reading.await?.map(|(_, key)| key)) })
    }

    pub fn write(key: Vec<u8>, cx: &App) -> Task<Result<()>> {
        cx.write_credentials(NAME, "arcus", &key)
    }
}

pub use system::{read, write};
