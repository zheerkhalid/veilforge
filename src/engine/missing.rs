//! Items that are no longer where VeilForge left them (1.4).
//!
//! Windows lets the owner of a folder rename or move a locked entry in it, so
//! a locked item can end up under another name or in another folder on the
//! same drive, still locked. [`Vault::look_for`] searches for it and
//! [`Vault::found_at`] tells the list where it is now. An item that is gone for good (deleted while it was open, on a drive
//! that was thrown away) is taken off the list with [`Vault::forget`].

use super::{
    acl, io_text, safety, volume, win, Error, Progress, Result, Vault, Verdict, INVISIBLE_ATTRS,
};
use crate::model::{Item, Kind, Mode, State};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long [`Vault::look_for`] searches at most.
const LOOK_TIME: Duration = Duration::from_secs(120);

/// Whether what is at `path` looks like `it` does while it is protected.
fn carries_protection(it: &Item, path: &Path) -> bool {
    match it.mode {
        Mode::Invisible => win::attributes(path)
            .map(|a| a & INVISIBLE_ATTRS == INVISIBLE_ATTRS)
            .unwrap_or(false),
        Mode::ReadOnly | Mode::NoRun => win::get_sddl(path, false)
            .map(|d| acl::strip_deny(&d, it.mode) != d)
            .unwrap_or(false),
        _ => acl::is_locked(path),
    }
}

impl Vault {
    /// Searches the drive of a missing item for it: first the folder it was
    /// in (and what is inside), then outwards, up to the whole drive. A move
    /// on the same drive keeps the creation time and the protection, so both
    /// have to match. Only looks; [`Vault::found_at`] takes the place over.
    pub fn look_for(
        &self,
        id: &str,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<PathBuf> {
        let it = self.find(id)?;
        let not_found = |why: &str| {
            Error::NotFound(format!(
                "\"{}\" was not found{why}. If it is in the Recycle Bin, restore it. If its drive is not connected, connect it.",
                it.name
            ))
        };
        if !Self::can_be_found(&it) {
            return Err(not_found(" in the holding folder"));
        }
        let taken: Vec<String> = self.items.iter().map(|i| safety::norm(&i.original)).collect();
        let started = Instant::now();
        let mut done: HashSet<String> = HashSet::new();
        let mut looked = 0u64;
        // Tests stay inside their folder.
        let limit = self.env.sandbox.then(|| self.env.data_dir.parent()).flatten();
        let mut start = Path::new(&it.original).parent();
        while let Some(root) = start {
            let mut stack = vec![root.to_path_buf()];
            while let Some(dir) = stack.pop() {
                if !done.insert(safety::norm(&dir.to_string_lossy())) {
                    continue;
                }
                if cancel.load(Ordering::SeqCst) {
                    return Err(Error::NotFound("Stopped before it was found.".into()));
                }
                if started.elapsed() > LOOK_TIME {
                    return Err(not_found(" in two minutes of looking"));
                }
                looked += 1;
                if looked % 50 == 1 {
                    progress(Progress {
                        done: 0,
                        total: 0,
                        what: dir.to_string_lossy().into_owned(),
                    });
                }
                let Ok(entries) = win::list(&dir) else {
                    continue;
                };
                for e in entries {
                    if e.stat.is_link() {
                        continue;
                    }
                    let path = dir.join(&e.name);
                    let same_kind = e.stat.is_dir() == (it.kind == Kind::Folder);
                    if same_kind && e.stat.created == it.saved.created {
                        let ours = if it.open_since.is_some() {
                            // No protection to go by: the name or the size too.
                            e.name.eq_ignore_ascii_case(&it.name)
                                || (it.kind == Kind::File && e.stat.size == it.size)
                        } else {
                            carries_protection(&it, &path)
                        };
                        let key = safety::norm(&path.to_string_lossy());
                        if ours && !taken.contains(&key) && !key.contains("\\$recycle.bin\\") {
                            return Ok(path);
                        }
                    }
                    if e.stat.is_dir() {
                        stack.push(path);
                    }
                }
            }
            if limit.is_some_and(|l| safety::norm(&l.to_string_lossy()) == safety::norm(&root.to_string_lossy())) {
                break;
            }
            start = root.parent();
        }
        Err(not_found(" on its drive"))
    }

    /// Whether [`Vault::found_at`] makes sense for a missing item: one that was
    /// hidden sits in the holding folder and cannot be moved by accident.
    pub fn can_be_found(it: &Item) -> bool {
        !it.hides() || it.open_since.is_some()
    }

    /// The missing item `id` is now at `place`: checks that this really is a
    /// protected item of that kind and remembers the new place. Nothing on
    /// the disk is changed but the stand-in shortcut and the recovery copy.
    pub fn found_at(&mut self, id: &str, place: &Path) -> Result<()> {
        let _lock = self.enter()?;
        let old = self.find(id)?;
        if self.inspect(&old, false).0 != State::Missing {
            return Err(Error::Refused(format!(
                "\"{}\" is not missing. It is at its place.",
                old.name
            )));
        }
        if !Self::can_be_found(&old) {
            return Err(Error::Refused(format!(
                "\"{}\" was hidden in the holding folder, so it cannot have been moved in File Explorer.",
                old.name
            )));
        }
        let others: Vec<Item> = self
            .items
            .iter()
            .filter(|i| i.id != old.id)
            .cloned()
            .collect();
        let pre = safety::precheck_with(
            &self.env,
            &safety::Special::real(&self.env),
            place,
            &others,
            0,
        );
        if pre.verdict == Verdict::Refuse {
            return Err(Error::Refused(pre.refusal.unwrap_or_default()));
        }
        let now = pre.path;
        let st = win::stat(&now).map_err(|e| io_text("The item cannot be read", e))?;
        let kind = if st.is_dir() { Kind::Folder } else { Kind::File };
        if st.is_link() || kind != old.kind {
            return Err(Error::Refused(format!(
                "\"{}\" was a {}. Choose the same one, under its new name or in its new place.",
                old.name,
                if old.kind == Kind::Folder { "folder" } else { "file" }
            )));
        }
        if !volume::same_volume(&Self::recovery_path(&old)?, &now) {
            return Err(Error::CrossVolume(
                "This is on another drive, and a protected item cannot get there. Take the old entry off the list and protect this one anew."
                    .into(),
            ));
        }
        // An open item carries no protection to recognise it by; a protected
        // one has to look protected and be as old as the one in the list.
        if old.open_since.is_none()
            && !(st.created == old.saved.created && carries_protection(&old, &now))
        {
            return Err(Error::Refused(format!(
                "This does not carry the protection VeilForge gave \"{}\", so it is not that item.",
                old.name
            )));
        }
        let mut new = old.clone();
        new.original = now.to_string_lossy().into_owned();
        new.name = now
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        new.volume = volume::root_of(&now).unwrap_or_default();
        if old.mode == Mode::Ask {
            let s = crate::standin::standin_path(&now);
            let same = old
                .standin
                .as_deref()
                .is_some_and(|o| safety::norm(o) == safety::norm(&s.to_string_lossy()));
            if !same && win::exists(&s) {
                return Err(Error::Refused(format!(
                    "A shortcut named \"{}\" already exists next to the item. Move or rename it, then try again.",
                    new.name
                )));
            }
            new.standin = Some(s.to_string_lossy().into_owned());
        }
        self.write_recovery(&new)?;
        let items = self
            .items
            .iter()
            .map(|i| if i.id == new.id { new.clone() } else { i.clone() })
            .collect();
        self.save(items)?;
        if old.standin != new.standin {
            if let Some(s) = &old.standin {
                let _ = self.remove_standin(&old, Path::new(s));
            }
        }
        if old.mode == Mode::Ask && old.open_since.is_none() {
            self.make_standin(&new)?;
        }
        Ok(())
    }

    /// Takes a missing item off the list. Refused while the item is where the
    /// list says: that one has to be unlocked, or it would stay protected with
    /// nothing left to unlock it.
    pub fn forget(&mut self, id: &str) -> Result<()> {
        let _lock = self.enter()?;
        let it = self.find(id)?;
        if self.inspect(&it, false).0 != State::Missing {
            return Err(Error::Refused(format!(
                "\"{}\" is still there. Unlock it permanently instead: that puts it back as it was and takes it off the list.",
                it.name
            )));
        }
        let items = self
            .items
            .iter()
            .filter(|i| i.id != it.id)
            .cloned()
            .collect();
        self.save(items)?;
        if let Some(s) = &it.standin {
            let _ = self.remove_standin(&it, Path::new(s));
        }
        let _ = self.delete_recovery(&it);
        Ok(())
    }
}
