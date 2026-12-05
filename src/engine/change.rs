//! Changing how an item is protected (1.3), without taking it off the list.
//!
//! A change is one journaled transaction per item, in two halves:
//!
//! 1. **out**: the item is brought back from its old mode to its original
//!    state (the same steps as unlocking for now; its recovery copy keeps
//!    describing the old mode);
//! 2. the new mode is planned from that original state, and the plan is
//!    written to the journal (`change.plan`);
//! 3. **in**: the new mode is applied, and the map is saved with the item in
//!    its new mode (same id, group, pattern and date).
//!
//! After a crash, a journal without a plan record is rolled back (the old mode
//! is applied again), and one with a plan record is finished (the new mode is
//! applied). If finishing does not work, the old mode is put back instead. So
//! an item always ends in its old or its new protected state, and it never
//! leaves the list. A change that fails with an ordinary error (a file that is
//! open, a name that is taken) is rolled back to the old mode at once.
//!
//! The original place of a hidden item is only needed between the moment it
//! comes out of the holding folder and the moment the new mode takes it back
//! in (or locks it in place). If something else has taken that name in the
//! meantime, nothing is touched and the item stays as it was.

use super::{
    safety, store, volume, win, Ctx, Error, Progress, ProtectOptions, Record, Result, Vault, QUIET,
};
use crate::model::{Item, Kind, Mode, State};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Every journal step of a change, as accepted by [`super::Env::crash_after`].
/// `change-out.*` are the steps that bring the item out of its old mode,
/// `change-in.*` the ones that apply the new mode.
pub const CHANGE_STEPS: &[&str] = &[
    "change.begin",
    "change-out.standin",
    "change-out.unscramble-part",
    "change-out.unscramble",
    "change-out.move",
    "change-out.acl",
    "change-out.acl-children",
    "change-out.attributes",
    "change-out.times",
    "change-out.recovery",
    "change.plan",
    "change-in.hold-folder",
    "change-in.move",
    "change-in.scramble-part",
    "change-in.scramble",
    "change-in.attributes",
    "change-in.acl-children",
    "change-in.acl",
    "change-in.recovery",
    "change-in.standin",
    "change.save",
    "change.cleanup",
];

/// The new way to protect, as chosen in the "Change mode" dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeChange {
    pub mode: Mode,
    /// `Mode::Ask`: hide underneath (true) or lock in place.
    pub ask_hidden: bool,
    /// Hidden folders: also scramble the names inside.
    pub scramble: bool,
    /// Invisible folders: also mark everything inside.
    pub deep: bool,
}

impl ModeChange {
    /// The new mode with the usual options (scramble names, everything inside).
    pub fn to(mode: Mode) -> ModeChange {
        ModeChange {
            mode,
            ask_hidden: true,
            scramble: true,
            deep: true,
        }
    }

    pub fn hides(&self) -> bool {
        self.mode == Mode::Hide || (self.mode == Mode::Ask && self.ask_hidden)
    }

    pub fn uses_acl(&self) -> bool {
        self.mode.uses_acl(self.ask_hidden)
    }

    /// What the item would look like in the new mode: (mode, ask_hidden,
    /// scrambled, deep), the way [`Vault::protect`] records them.
    fn effective(&self, kind: Kind) -> (Mode, bool, bool, bool) {
        let folder = kind == Kind::Folder;
        (
            self.mode,
            self.mode == Mode::Ask && self.ask_hidden,
            self.hides() && self.scramble && folder,
            self.mode == Mode::Invisible && self.deep && folder,
        )
    }

    /// The new mode in words, with the option that matters ("Ask on open
    /// (locked underneath)").
    pub fn describe(&self) -> String {
        match self.mode {
            Mode::Ask if !self.ask_hidden => "Ask on open (locked in place)".to_string(),
            m => m.title().to_string(),
        }
    }
}

/// What to do with items that are open for now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenItems {
    /// Lock them again in their old mode, then change it.
    LockFirst,
    /// Leave them open and as they are.
    Skip,
}

/// What a change did to one item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Changed {
    /// From this mode to the new one.
    Switched { from: Mode },
    /// It already was in the new mode (with the same options).
    Already,
    /// It is open for now and the caller chose to skip such items.
    SkippedOpen,
}

impl Changed {
    /// One short line for a report.
    pub fn text(&self, change: &ModeChange) -> String {
        match self {
            Changed::Switched { from } => format!("{} → {}", from.title(), change.describe()),
            Changed::Already => format!("Already {}, left as it is", change.describe()),
            Changed::SkippedOpen => "Open for now, skipped. It keeps its old mode.".to_string(),
        }
    }
}

/// What the dialog and the command line can tell before anything is touched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Assessment {
    Switch,
    Already,
    /// Open for now: locked first, or skipped, as the user chooses.
    Open,
    /// Will not be changed, and why.
    Refused(String),
}

/// True when the item is already protected exactly as `change` asks.
pub fn already(it: &Item, change: &ModeChange) -> bool {
    change.effective(it.kind) == (it.mode, it.ask_hidden, it.scrambled, it.deep)
}

/// Why `change` must not hide this item: a sync program would take the
/// move for a delete. Looks at the place (the item itself may be hidden).
pub fn cloud_refusal(sp: &safety::Special, it: &Item, change: &ModeChange) -> Option<String> {
    if !change.hides() || it.hides() {
        // Already hidden: nothing new leaves the synced folder.
        return None;
    }
    let orig = Path::new(&it.original);
    let synced = safety::in_cloud_folder(sp, &it.original)
        || [Some(orig), orig.parent()].into_iter().flatten().any(|p| {
            win::attributes(p)
                .map(|a| safety::looks_cloud_synced(p, a))
                .unwrap_or(false)
        });
    synced.then(|| {
        "This item is in a cloud-synced folder. Hiding it would look like a delete to the sync program, which may then remove it from the cloud and your other devices. Choose Lock or Read only for it."
            .to_string()
    })
}

/// The rules that need no unlocked map (only the item, its state and a few
/// metadata calls): used by the dialog for its summary, by the command line
/// and by [`Vault::change_mode`] before anything is touched.
pub fn assess(it: &Item, state: State, change: &ModeChange, sp: &safety::Special) -> Assessment {
    if already(it, change) {
        return Assessment::Already;
    }
    if state == State::Missing {
        return Assessment::Refused(format!(
            "\"{}\" is not where VeilForge left it, so its mode cannot be changed. Run the health check first.",
            it.name
        ));
    }
    if change.mode == Mode::Ask && it.rule.is_some() {
        return Assessment::Refused(
            "\"Ask on open\" cannot be used for files a pattern found: it would leave a shortcut for every file."
                .into(),
        );
    }
    if it.reduced && change.uses_acl() {
        return Assessment::Refused(format!(
            "The drive of \"{}\" cannot store permissions, so it can only be hidden or made invisible.",
            it.name
        ));
    }
    if let Some(why) = cloud_refusal(sp, it, change) {
        return Assessment::Refused(why);
    }
    if it.open_since.is_some() || state == State::Open {
        return Assessment::Open;
    }
    Assessment::Switch
}

/// "12 items: 8 Hide and lock → Read only, 4 already Read only, skipped".
pub fn summary(assessed: &[(&Item, Assessment)], change: &ModeChange) -> String {
    let total = assessed.len();
    let mut from: Vec<(Mode, usize)> = Vec::new();
    let (mut already, mut open, mut refused) = (0usize, 0usize, 0usize);
    for (it, a) in assessed {
        match a {
            Assessment::Switch => match from.iter_mut().find(|(m, _)| *m == it.mode) {
                Some((_, n)) => *n += 1,
                None => from.push((it.mode, 1)),
            },
            Assessment::Already => already += 1,
            Assessment::Open => open += 1,
            Assessment::Refused(_) => refused += 1,
        }
    }
    let target = change.describe();
    let mut parts: Vec<String> = from
        .iter()
        .map(|(m, n)| format!("{n} {} → {target}", m.title()))
        .collect();
    if open > 0 {
        parts.push(format!("{open} open for now"));
    }
    if already > 0 {
        parts.push(format!("{already} already {target}, skipped"));
    }
    if refused > 0 {
        parts.push(format!("{refused} cannot be changed"));
    }
    let head = if total == 1 {
        "1 item".to_string()
    } else {
        format!("{total} items")
    };
    if parts.is_empty() {
        head
    } else {
        format!("{head}: {}", parts.join(", "))
    }
}

impl Vault {
    /// Changes how one item is protected. The item keeps its place in the
    /// list, its id, group, pattern and date; only the mode changes.
    pub fn change_mode(
        &mut self,
        id: &str,
        change: &ModeChange,
        open: OpenItems,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Changed> {
        let special = safety::Special::real(&self.env);
        self.change_mode_with(&special, id, change, open, progress)
    }

    pub(super) fn change_mode_with(
        &mut self,
        special: &safety::Special,
        id: &str,
        change: &ModeChange,
        open: OpenItems,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Changed> {
        let _ = self.refresh();
        let it = self.find(id)?;
        if already(&it, change) {
            return Ok(Changed::Already);
        }
        if it.open_since.is_some() {
            if open == OpenItems::Skip {
                return Ok(Changed::SkippedOpen);
            }
            say(progress, "Locking it again first");
            self.relock(id, progress)?;
        }
        let _lock = self.enter()?;
        let it = self.find(id)?;
        let state = self.inspect(&it, false).0;
        match assess(&it, state, change, special) {
            Assessment::Already => return Ok(Changed::Already),
            Assessment::Refused(why) => {
                return Err(if state == State::Missing {
                    Error::NotFound(why)
                } else {
                    Error::Refused(why)
                })
            }
            Assessment::Open => {
                return Err(Error::Refused(format!(
                    "\"{}\" is open for now. Lock it again first.",
                    it.name
                )))
            }
            Assessment::Switch => {}
        }
        self.change_precheck(&it, change)?;
        let from = it.mode;
        let r = self.run_change(&it, change, progress);
        self.finish(r).map(|()| Changed::Switched { from })
    }

    /// The checks that need the disk, before anything is touched.
    fn change_precheck(&self, it: &Item, change: &ModeChange) -> Result<()> {
        let orig = PathBuf::from(&it.original);
        if it.hides() && win::exists(&orig) {
            return Err(Error::Refused(format!(
                "Something else now has the name \"{}\" at its original place. To change the mode, the item has to come back there for a moment. Move or rename the other one, then try again. Nothing was changed.",
                it.name
            )));
        }
        if change.mode == Mode::Ask {
            let s = crate::standin::standin_path(&orig);
            let own = it
                .standin
                .as_deref()
                .is_some_and(|o| safety::norm(o) == safety::norm(&s.to_string_lossy()));
            if win::exists(&s) && !own {
                return Err(Error::Refused(format!(
                    "A shortcut named \"{}\" already exists next to the item, where the stand-in would go. Move or rename it, then try again. Nothing was changed.",
                    it.name
                )));
            }
        }
        if change.uses_acl() && !volume::info_for(&orig).acl {
            return Err(Error::Unsupported(format!(
                "The drive of \"{}\" cannot store permissions, so it can only be hidden or made invisible.",
                it.name
            )));
        }
        if !it.hides()
            && it.kind == Kind::File
            && change.mode != Mode::Invisible
            && win::exists(&orig)
            && win::in_use(&orig)
        {
            return Err(Error::InUse(format!(
                "\"{}\" is open in another program. Close it and try again. Nothing was changed.",
                it.name
            )));
        }
        Ok(())
    }

    fn run_change(
        &mut self,
        old: &Item,
        change: &ModeChange,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<()> {
        let main = Ctx {
            prefix: Some("change"),
        };
        let out = Ctx {
            prefix: Some("change-out"),
        };
        let inn = Ctx {
            prefix: Some("change-in"),
        };
        store::journal_clear(&self.env.data_dir)
            .map_err(|e| super::io_text("The journal could not be cleared", e))?;
        self.journal_put(&Record::Change {
            from: Box::new(old.clone()),
            mode: change.mode,
        })?;
        step!(self, &main, "begin", Ok::<(), Error>(()));
        // Out of the old mode; the recovery copy keeps describing it.
        say(progress, &format!("Taking off {}", old.mode.title()));
        self.undo(old, &out, Some(old), progress)?;
        say(progress, "Looking at the item");
        let options = ProtectOptions {
            mode: change.mode,
            ask_hidden: change.ask_hidden,
            scramble: change.scramble,
            group: old.group.clone(),
            deep: change.deep,
            rule: old.rule.clone(),
        };
        let new = self.plan(Path::new(&old.original), &options, Some(old))?;
        self.journal_put(&Record::Planned(Box::new(new.clone())))?;
        step!(self, &main, "plan", Ok::<(), Error>(()));
        say(progress, &format!("Applying {}", change.describe()));
        self.apply(&new, &inn, true, progress)?;
        say(progress, "Saving");
        let mut items = self.items.clone();
        if let Some(slot) = items.iter_mut().find(|i| i.id == new.id) {
            *slot = new.clone();
        }
        step!(self, &main, "save", self.save(items));
        step!(self, &main, "cleanup", self.drop_old_recovery(old, &new));
        Ok(())
    }

    /// The old recovery copy, when the new one lives elsewhere (an item that
    /// was hidden under an older holding folder name).
    fn drop_old_recovery(&self, old: &Item, new: &Item) -> Result<()> {
        let same = match (&old.extra.recovery, &new.extra.recovery) {
            (Some(a), Some(b)) => safety::norm(a) == safety::norm(b),
            _ => true,
        };
        if same {
            Ok(())
        } else {
            self.delete_recovery(old)
        }
    }

    /// Brings an interrupted change to the old or the new mode. Returns the
    /// result and the line for the user. Called with the lock held.
    pub(super) fn recover_change(
        &mut self,
        from: Item,
        planned: Option<Item>,
        failed_cleanly: bool,
    ) -> (Result<()>, String) {
        let name = from.name.clone();
        let mut quiet = |_: Progress| {};
        if self.item(&from.id).is_none() {
            // Never removed by a change; nothing to bring back to the list.
            return (Ok(()), String::new());
        }
        let back = |v: &mut Vault, q: &mut dyn FnMut(Progress)| -> Result<()> {
            if let Some(new) = &planned {
                v.undo(new, &QUIET, Some(&from), q)?;
                if new.extra.recovery != from.extra.recovery {
                    let _ = v.delete_recovery(new);
                }
            }
            v.apply(&from, &QUIET, false, q)?;
            v.put_in_map(&from)
        };
        let Some(new) = planned.clone() else {
            let r = back(self, &mut quiet);
            let line = if failed_cleanly {
                String::new()
            } else {
                format!(
                    "Changing how \"{name}\" is protected was interrupted. It is protected as before ({}).",
                    from.mode.title()
                )
            };
            return (r, line);
        };
        if failed_cleanly {
            return (back(self, &mut quiet), String::new());
        }
        // A crash after the plan was written: finish the change.
        let forward = self
            .apply(&new, &QUIET, false, &mut quiet)
            .and_then(|()| self.put_in_map(&new))
            .and_then(|()| self.drop_old_recovery(&from, &new));
        match forward {
            Ok(()) => (
                Ok(()),
                format!(
                    "Changing how \"{name}\" is protected was interrupted. It was finished: it is now {}.",
                    new.mode.title()
                ),
            ),
            Err(_) => (
                back(self, &mut quiet),
                format!(
                    "Changing how \"{name}\" is protected was interrupted and could not be finished. It is protected as before ({}).",
                    from.mode.title()
                ),
            ),
        }
    }

    /// Replaces the map entry with the same id (saves only when it differs).
    fn put_in_map(&mut self, it: &Item) -> Result<()> {
        if self.item(&it.id) == Some(it) {
            return Ok(());
        }
        let mut items = self.items.clone();
        match items.iter_mut().find(|i| i.id == it.id) {
            Some(slot) => *slot = it.clone(),
            None => items.push(it.clone()),
        }
        self.save(items)
    }

    /// Changes the mode of a pattern rule: new matches get the new mode, and
    /// every item it found so far is changed too. Returns one line per item.
    pub fn change_rule_mode(
        &mut self,
        rule: &str,
        change: &ModeChange,
        open: OpenItems,
        cancel: Option<&AtomicBool>,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Vec<(String, Result<Changed>)>> {
        let special = safety::Special::real(&self.env);
        self.change_rule_mode_with(&special, rule, change, open, cancel, progress)
    }

    pub(super) fn change_rule_mode_with(
        &mut self,
        special: &safety::Special,
        rule: &str,
        change: &ModeChange,
        open: OpenItems,
        cancel: Option<&AtomicBool>,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Vec<(String, Result<Changed>)>> {
        if change.mode == Mode::Ask {
            return Err(Error::Refused(
                "\"Ask on open\" cannot be used for patterns: it would leave a shortcut for every file. Choose another way to protect them."
                    .into(),
            ));
        }
        {
            let _lock = self.enter()?;
            let Some(r) = self.rules.iter().find(|r| r.id == rule).cloned() else {
                return Err(Error::NotFound("This pattern is no longer in the list.".into()));
            };
            if let Some(why) =
                super::patterns::cloud_refusal(special, Path::new(&r.folder), change.mode)
            {
                return Err(Error::Refused(why));
            }
            if r.mode != change.mode {
                if let Some(slot) = self.rules.iter_mut().find(|x| x.id == rule) {
                    slot.mode = change.mode;
                }
                self.save(self.items.clone())?;
            }
        }
        let ids: Vec<String> = self
            .items
            .iter()
            .filter(|i| i.rule.as_deref() == Some(rule))
            .map(|i| i.id.clone())
            .collect();
        Ok(self.change_many_with(special, &ids, change, open, cancel, progress))
    }

    /// Changes several items one after the other. `cancel` is looked at
    /// between items: what was changed stays changed, the rest is left
    /// alone (and not listed).
    pub fn change_many(
        &mut self,
        ids: &[String],
        change: &ModeChange,
        open: OpenItems,
        cancel: Option<&AtomicBool>,
        progress: &mut dyn FnMut(Progress),
    ) -> Vec<(String, Result<Changed>)> {
        let special = safety::Special::real(&self.env);
        self.change_many_with(&special, ids, change, open, cancel, progress)
    }

    fn change_many_with(
        &mut self,
        special: &safety::Special,
        ids: &[String],
        change: &ModeChange,
        open: OpenItems,
        cancel: Option<&AtomicBool>,
        progress: &mut dyn FnMut(Progress),
    ) -> Vec<(String, Result<Changed>)> {
        let count = ids.len();
        let mut out = Vec::new();
        for (index, id) in ids.iter().enumerate() {
            if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
                break;
            }
            let name = self.item(id).map(|i| i.name.clone()).unwrap_or_default();
            let r = self.change_mode_with(special, id, change, open, &mut |p| {
                progress(fold(index, count, &name, p));
            });
            out.push((id.clone(), r));
        }
        out
    }
}

fn say(progress: &mut dyn FnMut(Progress), what: &str) {
    progress(Progress {
        done: 0,
        total: 0,
        what: what.to_string(),
    });
}

/// Progress of item `index` of `count`, as one bar.
fn fold(index: usize, count: usize, name: &str, p: Progress) -> Progress {
    let inner = if p.total > 0 {
        (p.done as f64 / p.total as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Progress {
        done: ((index as f64 + inner) * 1000.0) as u64,
        total: count as u64 * 1000,
        what: if p.what.is_empty() {
            name.to_string()
        } else {
            format!("{name}: {}", p.what)
        },
    }
}
