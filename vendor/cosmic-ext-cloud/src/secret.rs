//! Account passwords in the Secret Service (GNOME Keyring, KWallet, or the portal inside a sandbox),
//! filed under the app and the account id. They never reach the settings file or the logs.

use std::collections::HashMap;

fn attributes<'a>(app: &'a str, account: &'a str) -> HashMap<&'a str, &'a str> {
    HashMap::from([("application", app), ("account", account)])
}

/// Stores or replaces the password of `account`.
pub async fn store(app: &str, account: &str, label: &str, password: &str) -> Result<(), String> {
    let k = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
    k.unlock().await.map_err(|e| e.to_string())?;
    k.create_item(label, &attributes(app, account), password, true)
        .await
        .map_err(|e| e.to_string())
}

/// The password of `account`, or `None` when none is stored.
pub async fn load(app: &str, account: &str) -> Result<Option<String>, String> {
    let k = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
    let items = k
        .search_items(&attributes(app, account))
        .await
        .map_err(|e| e.to_string())?;
    let Some(item) = items.first() else {
        return Ok(None);
    };
    if item.is_locked().await.map_err(|e| e.to_string())? {
        item.unlock().await.map_err(|e| e.to_string())?;
    }
    let s = item.secret().await.map_err(|e| e.to_string())?;
    Ok(Some(String::from_utf8_lossy(s.as_bytes()).into_owned()))
}

/// What [`load_unlocked`] found.
#[derive(Clone, PartialEq, Eq)]
pub enum Stored {
    Password(String),
    Missing,
    /// The keyring is locked, and was left so.
    Locked,
}

/// [`load`] for a run nobody watches: it never asks to unlock the keyring or to make one.
pub async fn load_unlocked(app: &str, account: &str) -> Result<Stored, String> {
    // Inside a Flatpak sandbox the portal opens the keyring without asking anything.
    if std::path::Path::new("/.flatpak-info").exists() {
        return Ok(load(app, account)
            .await?
            .map_or(Stored::Missing, Stored::Password));
    }
    let service = oo7::dbus::Service::new().await.map_err(|e| e.to_string())?;
    let default = service
        .with_alias(oo7::dbus::Service::DEFAULT_COLLECTION)
        .await
        .map_err(|e| e.to_string())?;
    let Some(collection) = default else {
        return Ok(Stored::Missing);
    };
    let items = collection
        .search_items(&attributes(app, account))
        .await
        .map_err(|e| e.to_string())?;
    let Some(item) = items.first() else {
        return Ok(Stored::Missing);
    };
    if item.is_locked().await.map_err(|e| e.to_string())? {
        return Ok(Stored::Locked);
    }
    let s = item.secret().await.map_err(|e| e.to_string())?;
    Ok(Stored::Password(
        String::from_utf8_lossy(s.as_bytes()).into_owned(),
    ))
}

/// Forgets the password of `account`.
pub async fn remove(app: &str, account: &str) -> Result<(), String> {
    let k = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
    k.delete(&attributes(app, account))
        .await
        .map_err(|e| e.to_string())
}
