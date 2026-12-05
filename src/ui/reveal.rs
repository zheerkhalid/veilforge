//! "Open in File Explorer" (1.3). Unlocking never opens anything by itself:
//! File Explorer is only started by this explicit action. (The stand-in of an
//! "Ask on open" item still opens its item after the password, because that
//! is what it is for; that lives in `crate::openflow`.)

use crate::model::{Item, Kind, Mode, State};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What "Open in File Explorer" does for an item right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// It can be reached: open this folder, or show this file selected.
    Open { path: PathBuf, folder: bool },
    /// It is locked: offer to unlock it for now first, then open it.
    UnlockFirst,
    /// It cannot be opened, and why.
    Unavailable(String),
}

/// Whether the item can be reached at its place in this mode while it is
/// protected: it stays there and stays readable.
fn readable_in_place(item: &Item) -> bool {
    matches!(item.mode, Mode::ReadOnly | Mode::NoRun | Mode::Invisible)
}

pub fn decide(item: &Item, state: State) -> Reveal {
    let open = Reveal::Open {
        path: PathBuf::from(&item.original),
        folder: item.kind == Kind::Folder,
    };
    match state {
        State::Open => open,
        State::Missing => Reveal::Unavailable(
            "It is not where VeilForge left it. The Health check page says more.".into(),
        ),
        State::Locked | State::Tampered if readable_in_place(item) => open,
        State::Locked => Reveal::UnlockFirst,
        State::Tampered => Reveal::Unavailable(
            "Its protection was changed from outside. Repair it first, then unlock it.".into(),
        ),
    }
}

/// Whether the action can open the item without unlocking it first.
pub fn accessible(item: &Item, state: State) -> bool {
    matches!(decide(item, state), Reveal::Open { .. })
}

/// What the fake launcher noted: (path, opened as a folder).
pub type Opened = Arc<Mutex<Vec<(PathBuf, bool)>>>;

/// Starts File Explorer. Tests use [`Launcher::Fake`], which only notes what
/// would have been opened: no test ever starts File Explorer.
#[derive(Clone)]
pub enum Launcher {
    Real,
    Fake(Opened),
}

impl Launcher {
    pub fn fake() -> (Launcher, Opened) {
        let log = Arc::new(Mutex::new(Vec::new()));
        (Launcher::Fake(log.clone()), log)
    }

    pub fn open(&self, path: &Path, folder: bool) -> Result<(), String> {
        match self {
            Launcher::Real => crate::sys::open_in_explorer(path, folder),
            Launcher::Fake(log) => {
                if let Ok(mut l) = log.lock() {
                    l.push((path.to_path_buf(), folder));
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_reachable_items_open_and_locked_ones_offer_to_unlock_first() {
        for mode in Mode::ALL {
            let mut it = crate::demo::sample_item(mode);
            // Open for now: always reachable, folder opened as a folder.
            assert_eq!(
                decide(&it, State::Open),
                Reveal::Open {
                    path: PathBuf::from(&it.original),
                    folder: true
                }
            );
            let locked = decide(&it, State::Locked);
            if matches!(mode, Mode::ReadOnly | Mode::NoRun | Mode::Invisible) {
                assert!(matches!(locked, Reveal::Open { .. }), "{mode:?}");
                assert!(accessible(&it, State::Locked));
            } else {
                assert_eq!(locked, Reveal::UnlockFirst, "{mode:?}");
                assert!(!accessible(&it, State::Locked));
            }
            assert!(matches!(decide(&it, State::Missing), Reveal::Unavailable(_)));
            // A file is shown selected in its folder.
            it.kind = Kind::File;
            assert_eq!(
                decide(&it, State::Open),
                Reveal::Open {
                    path: PathBuf::from(&it.original),
                    folder: false
                }
            );
        }
    }

    #[test]
    fn the_fake_launcher_only_takes_notes() {
        let (launcher, log) = Launcher::fake();
        launcher.open(Path::new(r"D:\Work\a.txt"), false).unwrap();
        assert_eq!(
            log.lock().unwrap().as_slice(),
            &[(PathBuf::from(r"D:\Work\a.txt"), false)]
        );
    }
}
