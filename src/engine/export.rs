//! Exporting and importing the list of protected items (1.2).
//!
//! The export is one file holding the list (items, groups, pattern rules) and,
//! if wanted, the settings. It is sealed exactly like the map: Argon2id from
//! the master password with a fresh salt, then XChaCha20-Poly1305. Without the
//! master password the file says nothing, not even how many items it lists.
//! Importing adds what the current list does not know yet; nothing on the disk
//! is touched by an import.

use super::{crypto, safety, Error, Result, Vault};
use crate::model::{Item, Rule};
use serde::{Deserialize, Serialize};

/// The content of an export file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Export {
    pub version: u32,
    /// Unix seconds when it was written.
    pub written: i64,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// The settings file as it was (JSON), when the user included it.
    #[serde(default)]
    pub settings: Option<serde_json::Value>,
}

/// What an import added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    pub items: usize,
    pub rules: usize,
    /// Items the list already had (left as they are).
    pub known: usize,
    /// Items left out because the list already protects the same place, or a
    /// folder around it or inside it, under another entry: (name, why).
    pub conflicts: Vec<(String, String)>,
}

/// The file extension VeilForge suggests for exports.
pub const EXTENSION: &str = "vfexport";

/// Opens an export file with the master password it was written with.
pub fn read(bytes: &[u8], password: &str) -> Result<Export> {
    let header = crypto::Header::parse(crypto::MAGIC_EXPORT, bytes).ok_or_else(|| {
        Error::Corrupt("This is not a VeilForge export, or the file is damaged.".into())
    })?;
    let keys = crypto::Keys::derive(password, &header.kdf, &header.salt).map_err(Error::Io)?;
    let plain = keys
        .open(crypto::MAGIC_EXPORT, bytes)
        .map_err(|e| match e {
            crypto::OpenError::WrongKey => Error::WrongPassword,
            _ => Error::Corrupt("The export file is damaged.".into()),
        })?;
    serde_json::from_slice(&plain)
        .map_err(|_| Error::Corrupt("The export file is damaged.".into()))
}

/// Writes an export file. An older file of that name is only replaced once the
/// new one is completely on the disk.
pub fn write(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    super::store::write_atomic(path, bytes)
}

impl Vault {
    /// The whole list, sealed with the master password (which is checked first).
    pub fn export_list(
        &self,
        password: &str,
        settings: Option<serde_json::Value>,
    ) -> Result<Vec<u8>> {
        if !self.verify_password(password) {
            return Err(Error::WrongPassword);
        }
        let export = Export {
            version: 1,
            written: crate::util::now(),
            groups: self.groups.clone(),
            items: self.items.clone(),
            rules: self.rules.clone(),
            settings,
        };
        let plain = zeroize::Zeroizing::new(
            serde_json::to_vec(&export).map_err(|e| Error::Io(e.to_string()))?,
        );
        let keys = crypto::Keys::fresh(password, &self.env.kdf).map_err(Error::Io)?;
        Ok(keys.seal(crypto::MAGIC_EXPORT, &plain))
    }

    /// Adds the items and rules of an export that this list does not have yet.
    /// Items are added as they were exported; the health check then says
    /// which of them are really on this PC.
    ///
    /// An exported item whose place the list already protects under another
    /// entry (the same path, a folder around it or something inside it) is
    /// left out: two entries for one place would each put back their own
    /// recorded permissions over the other's protection.
    pub fn import_list(&mut self, export: &Export) -> Result<Imported> {
        let _lock = self.enter()?;
        let mut done = Imported::default();
        let mut items = self.items.clone();
        let mut added = Vec::new();
        for it in &export.items {
            if items.iter().any(|i| i.id == it.id) {
                done.known += 1;
                continue;
            }
            if let Some(other) = items
                .iter()
                .find(|i| safety::overlaps(&safety::norm(&i.original), &safety::norm(&it.original)))
            {
                let why = if safety::norm(&other.original) == safety::norm(&it.original) {
                    "The list already protects this place under another entry.".to_string()
                } else {
                    format!(
                        "It overlaps \"{}\", which the list already protects. Unlock that first.",
                        other.name
                    )
                };
                done.conflicts.push((it.name.clone(), why));
                continue;
            }
            items.push(it.clone());
            added.push(it.clone());
            done.items += 1;
        }
        for r in &export.rules {
            if !self.rules.iter().any(|x| x.id == r.id) {
                self.rules.push(r.clone());
                done.rules += 1;
            }
        }
        for g in &export.groups {
            if !g.is_empty() && !self.groups.contains(g) {
                self.groups.push(g.clone());
            }
        }
        if done.items + done.rules > 0 {
            self.save(items)?;
        }
        // Each item gets its recovery copy again under this map's keys, where
        // its holding folder is reachable.
        for it in &added {
            let _ = self.write_recovery(it);
        }
        Ok(done)
    }
}
