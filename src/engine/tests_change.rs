//! Changing the mode of protected items (1.3): every pair of modes, crashes
//! at every step, and the cases that must stop without touching anything.
//! Everything happens in sandbox folders in the temp folder.

use super::*;
use crate::engine::change::{
    assess, summary, Assessment, Changed, ModeChange, OpenItems, CHANGE_STEPS,
};
use std::sync::atomic::AtomicBool;

/// A mode as the dialogs offer it: Ask comes in two kinds.
#[derive(Clone, Copy, Debug)]
struct Variant {
    mode: Mode,
    ask_hidden: bool,
}

const VARIANTS: [Variant; 7] = [
    Variant { mode: Mode::Hide, ask_hidden: true },
    Variant { mode: Mode::Lock, ask_hidden: true },
    Variant { mode: Mode::Ask, ask_hidden: true },
    Variant { mode: Mode::Ask, ask_hidden: false },
    Variant { mode: Mode::ReadOnly, ask_hidden: true },
    Variant { mode: Mode::NoRun, ask_hidden: true },
    Variant { mode: Mode::Invisible, ask_hidden: true },
];

fn protect_as(v: Variant) -> ProtectOptions {
    ProtectOptions {
        ask_hidden: v.ask_hidden,
        group: "Papers".into(),
        ..opts(v.mode)
    }
}

fn change_to(v: Variant) -> ModeChange {
    ModeChange {
        ask_hidden: v.ask_hidden,
        ..ModeChange::to(v.mode)
    }
}

/// The disk shows exactly the protection `it` describes.
fn assert_protected_as(v: &Vault, it: &Item, root: &Path, what: &str) {
    let health = v.health();
    let h = health.iter().find(|h| h.id == it.id).expect("in the list");
    assert_eq!(h.state, State::Locked, "{what}: {h:?}");
    assert!(h.problem.is_empty(), "{what}: {h:?}");
    if it.hides() {
        assert!(!win::exists(root), "{what}: still at its place");
    } else if matches!(it.mode, Mode::Lock | Mode::Ask) {
        assert!(acl::is_locked(root), "{what}: not locked");
    } else if it.uses_acl() {
        assert!(acl::has_deny(root, it), "{what}: no deny entry");
    } else {
        let a = win::attributes(root).unwrap();
        assert_eq!(a & INVISIBLE_ATTRS, INVISIBLE_ATTRS, "{what}: not invisible");
    }
    assert_eq!(
        win::exists(&crate::standin::standin_path(root)),
        it.mode == Mode::Ask,
        "{what}: stand-in"
    );
}

/// One recovery copy per item, and the hidden item itself: nothing left over.
fn assert_hold_tidy(env: &Env, v: &Vault, what: &str) {
    let expected: usize = v
        .items()
        .iter()
        .map(|i| 1 + i.hides() as usize)
        .sum();
    let found = hold::list(&hold_dir(env)).map(|l| l.len()).unwrap_or(0);
    assert_eq!(found, expected, "{what}: entries in the holding folder");
}

fn every_pair(folder: bool) {
    for from in VARIANTS {
        for to in VARIANTS {
            let what = format!(
                "{} {:?}/{} -> {:?}/{}",
                if folder { "folder" } else { "file" },
                from.mode,
                from.ask_hidden,
                to.mode,
                to.ask_hidden
            );
            let (sb, env) = sandbox("change");
            let work = sb.path().join("work");
            let fx = if folder {
                Fixture::tree(&work, "Switch me")
            } else {
                Fixture::file(&work, "Switch me.txt", b"keep these bytes")
            };
            let before = fx.snapshot();
            let mut v = Vault::create(env.clone(), PW).unwrap();
            let id = v.protect(&fx.root, &protect_as(from), &mut quiet()).unwrap();
            let was = v.item(&id).unwrap().clone();

            let r = v
                .change_mode(&id, &change_to(to), OpenItems::Skip, &mut quiet())
                .unwrap_or_else(|e| panic!("{what}: {e:?}"));
            let same = from.mode == to.mode
                && (from.mode != Mode::Ask || from.ask_hidden == to.ask_hidden);
            if same {
                assert_eq!(r, Changed::Already, "{what}");
            } else {
                assert_eq!(r, Changed::Switched { from: from.mode }, "{what}");
            }
            assert_eq!(v.items().len(), 1, "{what}");
            let now = v.item(&id).expect("same id").clone();
            assert_eq!(now.mode, to.mode, "{what}");
            assert_eq!(now.group, "Papers", "{what}");
            assert_eq!(now.locked_at, was.locked_at, "{what}");
            assert_eq!(now.original, was.original, "{what}");
            assert_eq!(now.ask_hidden, to.mode == Mode::Ask && to.ask_hidden, "{what}");
            assert!(!store::journal_exists(&env.data_dir), "{what}");
            assert_protected_as(&v, &now, &fx.root, &what);
            assert_hold_tidy(&env, &v, &what);
            // Nothing readable about the item in the data folder.
            assert_data_dir_is_opaque(&env, &["Switch me", "keep these bytes", "Budget"]);
            // The map read again from disk says the same.
            drop(v);
            let mut v = Vault::open(env.clone(), PW).unwrap();
            assert_eq!(v.item(&id).unwrap(), &now, "{what}");

            v.release(&id, &mut quiet()).unwrap();
            fx.assert_restored(&before);
            assert!(hold::list(&hold_dir(&env)).unwrap().is_empty(), "{what}");
        }
    }
}

#[test]
fn every_mode_changes_to_every_other_on_files_and_restores_exactly() {
    every_pair(false);
}

#[test]
fn every_mode_changes_to_every_other_on_folders_and_restores_exactly() {
    every_pair(true);
}

#[test]
fn changing_twice_and_back_still_restores_exactly() {
    let (sb, env) = sandbox("change-chain");
    let fx = Fixture::tree(&sb.path().join("work"), "Chain");
    let before = fx.snapshot();
    let mut v = Vault::create(env.clone(), PW).unwrap();
    let id = v.protect(&fx.root, &opts(Mode::Hide), &mut quiet()).unwrap();
    for v_ in [
        VARIANTS[4], VARIANTS[6], VARIANTS[3], VARIANTS[1], VARIANTS[5], VARIANTS[2], VARIANTS[0],
    ] {
        v.change_mode(&id, &change_to(v_), OpenItems::Skip, &mut quiet())
            .unwrap();
        let it = v.item(&id).unwrap().clone();
        assert_protected_as(&v, &it, &fx.root, &format!("{v_:?}"));
        assert_hold_tidy(&env, &v, &format!("{v_:?}"));
    }
    // Hide again without scrambling is a change too.
    let plain = ModeChange {
        scramble: false,
        ..ModeChange::to(Mode::Hide)
    };
    assert_eq!(
        v.change_mode(&id, &plain, OpenItems::Skip, &mut quiet()).unwrap(),
        Changed::Switched { from: Mode::Hide }
    );
    assert!(!v.item(&id).unwrap().scrambled);
    v.release(&id, &mut quiet()).unwrap();
    fx.assert_restored(&before);
}

// --------------------------------------------------------------------------------------
// Crash recovery
// --------------------------------------------------------------------------------------

/// Crashes the change at `step`, reopens the map and checks that the item is
/// in the list with the same id, protected either in its old or its new
/// mode, with nothing left over; then that unlocking it restores everything
/// exactly. Returns whether the step was reached.
fn crash_change_at(step: &str, from: Variant, to: Variant, folder: bool) -> bool {
    let what = format!("{step} {from:?} -> {to:?} folder={folder}");
    let (sb, env) = sandbox("change-crash");
    let work = sb.path().join("work");
    let fx = if folder {
        Fixture::tree(&work, "Crash test folder")
    } else {
        Fixture::file(&work, "Crash test file.txt", b"must survive")
    };
    let before = fx.snapshot();
    let mut v = Vault::create(env.clone(), PW).unwrap();
    let id = v.protect(&fx.root, &protect_as(from), &mut quiet()).unwrap();
    let was = v.item(&id).unwrap().clone();
    drop(v);
    let crashing = Env {
        crash_after: Some(step.to_string()),
        ..env.clone()
    };
    let mut dying = Vault::open(crashing, PW).unwrap();
    let r = dying.change_mode(&id, &change_to(to), OpenItems::Skip, &mut quiet());
    let hit = match &r {
        Ok(_) => false,
        Err(Error::Io(t)) if t.contains("simulated crash") => true,
        Err(e) => panic!("{what}: unexpected error {e:?}"),
    };
    if hit {
        assert!(store::journal_exists(&env.data_dir), "{what}");
        assert_data_dir_is_opaque(&env, &["Crash test", "must survive", "Budget"]);
    }
    drop(dying);

    let mut v = Vault::open(env.clone(), PW).unwrap();
    assert!(!store::journal_exists(&env.data_dir), "{what}");
    assert_eq!(v.open_notes().len(), hit as usize, "{what}: {:?}", v.open_notes());
    assert_eq!(v.items().len(), 1, "{what}: never forgotten");
    let it = v.item(&id).expect("same id").clone();
    assert!(it.mode == from.mode || it.mode == to.mode, "{what}");
    assert!(it.open_since.is_none(), "{what}: never left open");
    assert_eq!(it.locked_at, was.locked_at, "{what}");
    assert_protected_as(&v, &it, &fx.root, &what);
    assert_hold_tidy(&env, &v, &what);
    // The recovery copy describes the mode the item is really in.
    assert_eq!(v.import_recovery().unwrap(), 0, "{what}");

    v.release(&id, &mut quiet()).unwrap();
    fx.assert_restored(&before);
    assert!(hold::list(&hold_dir(&env)).unwrap().is_empty(), "{what}");
    hit
}

fn crash_change_everywhere(from: Variant, to: Variant, folder: bool, expect: &[&str]) {
    let mut hits = Vec::new();
    for step in CHANGE_STEPS {
        if crash_change_at(step, from, to, folder) {
            hits.push(*step);
        }
    }
    for s in ["change.begin", "change.plan", "change.save", "change.cleanup"]
        .iter()
        .chain(expect)
    {
        assert!(hits.contains(s), "{from:?} -> {to:?} never reached {s}; hit {hits:?}");
    }
}

#[test]
fn crash_while_changing_hidden_scrambled_folder_to_lock() {
    crash_change_everywhere(
        VARIANTS[0],
        VARIANTS[1],
        true,
        &[
            "change-out.unscramble-part",
            "change-out.unscramble",
            "change-out.move",
            "change-out.times",
            "change-out.recovery",
            "change-in.attributes",
            "change-in.acl-children",
            "change-in.acl",
            "change-in.recovery",
        ],
    );
}

#[test]
fn crash_while_changing_locked_folder_to_ask_hidden() {
    crash_change_everywhere(
        VARIANTS[1],
        VARIANTS[2],
        true,
        &[
            "change-out.acl",
            "change-out.acl-children",
            "change-out.attributes",
            "change-in.hold-folder",
            "change-in.move",
            "change-in.scramble-part",
            "change-in.scramble",
            "change-in.standin",
        ],
    );
}

#[test]
fn crash_while_changing_ask_locked_file_to_hide() {
    crash_change_everywhere(
        VARIANTS[3],
        VARIANTS[0],
        false,
        &["change-out.standin", "change-out.acl", "change-in.move"],
    );
}

#[test]
fn crash_while_changing_read_only_folder_to_invisible() {
    crash_change_everywhere(
        VARIANTS[4],
        VARIANTS[6],
        true,
        &["change-out.acl-children", "change-in.attributes"],
    );
}

#[test]
fn crash_while_changing_invisible_file_to_block_programs() {
    crash_change_everywhere(
        VARIANTS[6],
        VARIANTS[5],
        false,
        &["change-out.attributes", "change-in.acl"],
    );
}

#[test]
fn change_steps_are_unique_and_well_formed() {
    let mut seen = std::collections::HashSet::new();
    for s in CHANGE_STEPS {
        assert!(seen.insert(*s), "{s} twice");
        let (op, name) = s.split_once('.').unwrap();
        assert!(["change", "change-out", "change-in"].contains(&op));
        assert!(!name.is_empty());
    }
}

// --------------------------------------------------------------------------------------
// What must stop
// --------------------------------------------------------------------------------------

#[test]
fn an_occupied_original_place_stops_the_change_and_touches_nothing() {
    let (sb, env) = sandbox("change-occupied");
    let work = sb.path().join("work");
    let fx = Fixture::file(&work, "Taken.txt", b"the real one");
    let before = fx.snapshot();
    let mut v = Vault::create(env.clone(), PW).unwrap();
    let id = v.protect(&fx.root, &opts(Mode::Hide), &mut quiet()).unwrap();
    // Someone saves another file under the same name meanwhile.
    std::fs::write(&fx.root, b"somebody else's").unwrap();
    let was = v.item(&id).unwrap().clone();
    let r = v.change_mode(&id, &ModeChange::to(Mode::Lock), OpenItems::Skip, &mut quiet());
    match r {
        Err(Error::Refused(t)) => assert!(t.contains("original place") && t.contains("Nothing was changed"), "{t}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(v.item(&id).unwrap(), &was);
    assert_eq!(std::fs::read(&fx.root).unwrap(), b"somebody else's");
    assert_eq!(v.state(&id), State::Locked);
    assert!(!store::journal_exists(&env.data_dir));
    // Once the name is free again, the change works.
    std::fs::remove_file(&fx.root).unwrap();
    v.change_mode(&id, &ModeChange::to(Mode::Lock), OpenItems::Skip, &mut quiet())
        .unwrap();
    assert!(acl::is_locked(&fx.root));
    v.release(&id, &mut quiet()).unwrap();
    fx.assert_restored(&before);
}

#[test]
fn a_change_that_fails_halfway_puts_the_old_mode_back() {
    let (sb, env) = sandbox("change-rollback");
    let fx = Fixture::tree(&sb.path().join("work"), "Busy folder");
    let before = fx.snapshot();
    let mut v = Vault::create(env.clone(), PW).unwrap();
    let id = v.protect(&fx.root, &opts(Mode::ReadOnly), &mut quiet()).unwrap();
    let was = v.item(&id).unwrap().clone();
    // A program has a file inside open: the folder cannot be moved away.
    let held = std::fs::File::open(fx.root.join("a.txt")).unwrap();
    let r = v.change_mode(&id, &ModeChange::to(Mode::Hide), OpenItems::Skip, &mut quiet());
    assert!(matches!(r, Err(Error::InUse(_))), "{r:?}");
    drop(held);
    let it = v.item(&id).unwrap().clone();
    assert_eq!(it.mode, Mode::ReadOnly);
    assert_eq!(it.id, was.id);
    assert_protected_as(&v, &it, &fx.root, "rolled back");
    assert_hold_tidy(&env, &v, "rolled back");
    assert!(!store::journal_exists(&env.data_dir));
    v.release(&id, &mut quiet()).unwrap();
    fx.snapshot_after_own_read(&before);
    fx.assert_restored(&before);
}

#[test]
fn items_open_for_now_are_skipped_or_locked_first() {
    let (sb, env) = sandbox("change-open");
    let fx = Fixture::file(&sb.path().join("work"), "Open.txt", b"open");
    let before = fx.snapshot();
    let mut v = Vault::create(env.clone(), PW).unwrap();
    let id = v.protect(&fx.root, &opts(Mode::Hide), &mut quiet()).unwrap();
    v.open_temporarily(&id, &mut quiet()).unwrap();
    let to = ModeChange::to(Mode::ReadOnly);
    let sp = safety::Special::real(&env);
    let it = v.item(&id).unwrap().clone();
    assert_eq!(assess(&it, State::Open, &to, &sp), Assessment::Open);

    assert_eq!(
        v.change_mode(&id, &to, OpenItems::Skip, &mut quiet()).unwrap(),
        Changed::SkippedOpen
    );
    assert_eq!(v.state(&id), State::Open);
    assert_eq!(v.item(&id).unwrap().mode, Mode::Hide);
    assert_eq!(std::fs::read(&fx.root).unwrap(), b"open");
    fx.snapshot_after_own_read(&before);

    assert_eq!(
        v.change_mode(&id, &to, OpenItems::LockFirst, &mut quiet()).unwrap(),
        Changed::Switched { from: Mode::Hide }
    );
    let it = v.item(&id).unwrap().clone();
    assert_eq!(it.mode, Mode::ReadOnly);
    assert_protected_as(&v, &it, &fx.root, "locked first");
    v.release(&id, &mut quiet()).unwrap();
    fx.assert_restored(&before);
}

#[test]
fn hiding_in_a_cloud_synced_folder_is_refused() {
    let (sb, env) = sandbox("change-cloud");
    let work = sb.path().join("work");
    let fx = Fixture::file(&work, "Synced.txt", b"synced");
    let before = fx.snapshot();
    let mut v = Vault::create(env.clone(), PW).unwrap();
    let id = v.protect(&fx.root, &opts(Mode::Lock), &mut quiet()).unwrap();
    let mut sp = safety::Special::real(&env);
    sp.cloud.push(work.clone());
    for to in [ModeChange::to(Mode::Hide), ModeChange::to(Mode::Ask)] {
        let it = v.item(&id).unwrap().clone();
        assert!(matches!(assess(&it, State::Locked, &to, &sp), Assessment::Refused(t) if t.contains("cloud")));
        let r = v.change_mode_with(&sp, &id, &to, OpenItems::Skip, &mut quiet());
        assert!(matches!(&r, Err(Error::Refused(t)) if t.contains("cloud")), "{r:?}");
        assert_eq!(v.item(&id).unwrap().mode, Mode::Lock);
        assert!(acl::is_locked(&fx.root));
    }
    // Ask on open locked in place does not move it: allowed.
    let ask_locked = ModeChange {
        ask_hidden: false,
        ..ModeChange::to(Mode::Ask)
    };
    v.change_mode_with(&sp, &id, &ask_locked, OpenItems::Skip, &mut quiet())
        .unwrap();
    v.change_mode_with(&sp, &id, &ModeChange::to(Mode::ReadOnly), OpenItems::Skip, &mut quiet())
        .unwrap();
    assert_eq!(v.item(&id).unwrap().mode, Mode::ReadOnly);
    v.release(&id, &mut quiet()).unwrap();
    fx.assert_restored(&before);
}

#[test]
fn a_missing_item_is_not_changed() {
    let (sb, env) = sandbox("change-missing");
    let fx = Fixture::file(&sb.path().join("work"), "Gone.txt", b"gone");
    let mut v = Vault::create(env.clone(), PW).unwrap();
    let id = v.protect(&fx.root, &opts(Mode::Invisible), &mut quiet()).unwrap();
    let aside = sb.path().join("work").join("Moved away.txt");
    std::fs::rename(&fx.root, &aside).unwrap();
    let r = v.change_mode(&id, &ModeChange::to(Mode::Lock), OpenItems::Skip, &mut quiet());
    assert!(matches!(r, Err(Error::NotFound(_))), "{r:?}");
    assert_eq!(v.item(&id).unwrap().mode, Mode::Invisible);
    std::fs::rename(&aside, &fx.root).unwrap();
    v.release(&id, &mut quiet()).unwrap();
}

// --------------------------------------------------------------------------------------
// Patterns, several items, the summary
// --------------------------------------------------------------------------------------

#[test]
fn changing_a_patterns_mode_changes_its_matches_and_later_ones() {
    let (sb, env) = sandbox("change-rule");
    let letters = sb.path().join("work").join("Letters");
    std::fs::create_dir_all(&letters).unwrap();
    let a = Fixture::file(&letters, "a.docx", b"a");
    let b = Fixture::file(&letters, "b.docx", b"b");
    let keep = Fixture::file(&letters, "notes.txt", b"not matched");
    let (sa, sb_) = (a.snapshot(), b.snapshot());
    let mut v = Vault::create(env.clone(), PW).unwrap();
    let rule = v
        .add_rule(&letters, vec!["*.docx".into()], false, Mode::Hide, "Letters")
        .unwrap();
    assert_eq!(v.rescan(&mut quiet()).len(), 2);
    let sp = safety::Special::real(&env);

    // Ask on open is refused for patterns, and nothing changes.
    assert!(v
        .change_rule_mode_with(&sp, &rule, &ModeChange::to(Mode::Ask), OpenItems::Skip, None, &mut quiet())
        .is_err());
    assert_eq!(v.rules()[0].mode, Mode::Hide);

    let results = v
        .change_rule_mode_with(
            &sp,
            &rule,
            &ModeChange::to(Mode::ReadOnly),
            OpenItems::Skip,
            None,
            &mut quiet(),
        )
        .unwrap();
    assert_eq!(results.len(), 2);
    assert!(results
        .iter()
        .all(|(_, r)| *r == Ok(Changed::Switched { from: Mode::Hide })));
    assert_eq!(v.rules()[0].mode, Mode::ReadOnly);
    for it in v.items() {
        assert_eq!(it.mode, Mode::ReadOnly);
        assert_eq!(it.rule.as_deref(), Some(rule.as_str()));
        assert_eq!(it.group, "Letters");
    }
    // A new match gets the new mode.
    let c = Fixture::file(&letters, "c.docx", b"c");
    let sc = c.snapshot();
    assert_eq!(v.rescan(&mut quiet()).len(), 1);
    assert!(v.items().iter().all(|i| i.mode == Mode::ReadOnly));
    assert_eq!(std::fs::read(&keep.root).unwrap(), b"not matched");

    // In a cloud-synced folder a pattern cannot be switched to hiding.
    let mut cloud = safety::Special::real(&env);
    cloud.cloud.push(letters.clone());
    let r = v.change_rule_mode_with(
        &cloud,
        &rule,
        &ModeChange::to(Mode::Hide),
        OpenItems::Skip,
        None,
        &mut quiet(),
    );
    assert!(matches!(&r, Err(Error::Refused(t)) if t.contains("cloud")), "{r:?}");
    assert_eq!(v.rules()[0].mode, Mode::ReadOnly);

    let restored = v.remove_rule(&rule, true, &mut quiet());
    assert!(restored.iter().all(|(_, r)| r.is_ok()), "{restored:?}");
    a.assert_restored(&sa);
    b.assert_restored(&sb_);
    c.assert_restored(&sc);
}

#[test]
fn cancel_stops_between_items_and_finished_ones_stay_changed() {
    let (sb, env) = sandbox("change-cancel");
    let work = sb.path().join("work");
    let files: Vec<Fixture> = (0..4)
        .map(|n| Fixture::file(&work, &format!("f{n}.txt"), b"x"))
        .collect();
    let mut v = Vault::create(env.clone(), PW).unwrap();
    let ids: Vec<String> = files
        .iter()
        .map(|f| v.protect(&f.root, &opts(Mode::Hide), &mut quiet()).unwrap())
        .collect();
    let cancel = AtomicBool::new(false);
    let results = v.change_many(
        &ids,
        &ModeChange::to(Mode::Lock),
        OpenItems::Skip,
        Some(&cancel),
        &mut |p: Progress| {
            // The user presses "Stop" while the second item is being changed.
            if p.done >= 1000 {
                cancel.store(true, Ordering::SeqCst);
            }
        },
    );
    assert_eq!(results.len(), 2, "the second one finishes, then it stops");
    assert!(results.iter().all(|(_, r)| r.is_ok()));
    let modes: Vec<Mode> = ids.iter().map(|id| v.item(id).unwrap().mode).collect();
    assert_eq!(modes, vec![Mode::Lock, Mode::Lock, Mode::Hide, Mode::Hide]);
    for id in &ids {
        assert_eq!(v.state(id), State::Locked);
    }
    for id in &ids {
        v.release(id, &mut quiet()).unwrap();
    }
}

#[test]
fn the_summary_counts_what_will_happen() {
    let (_sb, env) = sandbox("change-summary");
    let sp = safety::Special::real(&env);
    let mk = |mode: Mode, open: bool| {
        let mut it = crate::demo::sample_item(mode);
        if open {
            it.open_since = Some(1);
        }
        it
    };
    let items = [
        mk(Mode::Hide, false),
        mk(Mode::Hide, false),
        mk(Mode::Lock, false),
        mk(Mode::ReadOnly, false),
        mk(Mode::Hide, true),
    ];
    let to = ModeChange::to(Mode::ReadOnly);
    let assessed: Vec<(&Item, Assessment)> = items
        .iter()
        .map(|i| {
            let state = if i.open_since.is_some() { State::Open } else { State::Locked };
            (i, assess(i, state, &to, &sp))
        })
        .collect();
    assert_eq!(
        summary(&assessed, &to),
        "5 items: 2 Hide and lock → Read only, 1 Lock → Read only, 1 open for now, 1 already Read only, skipped"
    );
    let missing = assess(&items[0], State::Missing, &to, &sp);
    assert!(matches!(missing, Assessment::Refused(_)));
    let mut ruled = items[0].clone();
    ruled.rule = Some("r".into());
    assert!(matches!(
        assess(&ruled, State::Locked, &ModeChange::to(Mode::Ask), &sp),
        Assessment::Refused(t) if t.contains("pattern")
    ));
    let mut reduced = items[0].clone();
    reduced.reduced = true;
    assert!(matches!(
        assess(&reduced, State::Locked, &ModeChange::to(Mode::Lock), &sp),
        Assessment::Refused(_)
    ));
    assert_eq!(
        assess(&reduced, State::Locked, &ModeChange::to(Mode::Invisible), &sp),
        Assessment::Switch
    );
}

// --------------------------------------------------------------------------------------
// A crash at every step, for every pair of modes (review of 1.3.0)
// --------------------------------------------------------------------------------------

/// Crashes every change from `from` to every other variant, at every step,
/// on a file or a folder. `crash_change_at` checks each outcome: the item is
/// still in the list, protected in its old or its new mode, nothing is left
/// over, and unlocking it restores everything exactly. The begin, plan, save
/// and cleanup steps must be reached for every pair, and every step the two
/// halves can take is reached by at least one pair.
fn crash_every_pair_from(from: Variant, folder: bool) -> std::collections::HashSet<&'static str> {
    let mut all = std::collections::HashSet::new();
    for to in VARIANTS {
        let same = from.mode == to.mode
            && (from.mode != Mode::Ask || from.ask_hidden == to.ask_hidden);
        if same {
            continue;
        }
        let mut hits = Vec::new();
        for step in CHANGE_STEPS {
            if crash_change_at(step, from, to, folder) {
                hits.push(*step);
                all.insert(*step);
            }
        }
        for s in ["change.begin", "change.plan", "change.save", "change.cleanup"] {
            assert!(hits.contains(&s), "{from:?} -> {to:?} folder={folder} never reached {s}");
        }
        // The stand-in is removed first when leaving Ask and made last when
        // entering it.
        if from.mode == Mode::Ask {
            assert!(hits.contains(&"change-out.standin"), "{from:?} -> {to:?}: {hits:?}");
        }
        if to.mode == Mode::Ask {
            assert!(hits.contains(&"change-in.standin"), "{from:?} -> {to:?}: {hits:?}");
        }
        if folder && from.mode == Mode::Hide {
            assert!(hits.contains(&"change-out.unscramble-part"), "{from:?} -> {to:?}: {hits:?}");
        }
        if folder && to.mode == Mode::Hide {
            assert!(hits.contains(&"change-in.scramble-part"), "{from:?} -> {to:?}: {hits:?}");
        }
    }
    all
}

macro_rules! crash_pairs {
    ($($name:ident: $from:expr, $folder:expr;)*) => {$(
        #[test]
        fn $name() {
            crash_every_pair_from(VARIANTS[$from], $folder);
        }
    )*};
}

crash_pairs! {
    crash_every_pair_from_hide_file: 0, false;
    crash_every_pair_from_hide_folder: 0, true;
    crash_every_pair_from_lock_file: 1, false;
    crash_every_pair_from_lock_folder: 1, true;
    crash_every_pair_from_ask_hidden_file: 2, false;
    crash_every_pair_from_ask_hidden_folder: 2, true;
    crash_every_pair_from_ask_locked_file: 3, false;
    crash_every_pair_from_ask_locked_folder: 3, true;
    crash_every_pair_from_read_only_file: 4, false;
    crash_every_pair_from_read_only_folder: 4, true;
    crash_every_pair_from_block_programs_file: 5, false;
    crash_every_pair_from_block_programs_folder: 5, true;
    crash_every_pair_from_invisible_file: 6, false;
    crash_every_pair_from_invisible_folder: 6, true;
}

/// Review of 1.3.0: a hidden item comes back to its place for a moment. If
/// another program takes that name right then (after the checks, before the
/// move), the move must not replace the other file, and the item must stay
/// hidden in its old mode: neither file is lost.
#[test]
fn a_name_taken_while_a_hidden_item_comes_back_loses_neither_file() {
    for (to, folder) in [
        (VARIANTS[1], false),
        (VARIANTS[2], false),
        (VARIANTS[4], true),
        (VARIANTS[6], true),
    ] {
        let what = format!("{to:?} folder={folder}");
        let (sb, env) = sandbox("change-race");
        let work = sb.path().join("work");
        let fx = if folder {
            Fixture::tree(&work, "Raced folder")
        } else {
            Fixture::file(&work, "Raced.txt", b"the protected one")
        };
        let before = fx.snapshot();
        let mut v = Vault::create(env.clone(), PW).unwrap();
        let id = v.protect(&fx.root, &opts(Mode::Hide), &mut quiet()).unwrap();
        let was = v.item(&id).unwrap().clone();
        let root = fx.root.clone();
        let mut taken = false;
        let r = v.change_mode(&id, &change_to(to), OpenItems::Skip, &mut |p: Progress| {
            if p.what == "Putting it back" && !taken {
                std::fs::write(&root, b"somebody else's").unwrap();
                taken = true;
            }
        });
        assert!(taken, "{what}: the move was reached");
        assert!(r.is_err(), "{what}: {r:?}");
        assert_eq!(std::fs::read(&fx.root).unwrap(), b"somebody else's", "{what}");
        assert_eq!(v.item(&id).unwrap(), &was, "{what}: old mode, unchanged");
        assert!(!store::journal_exists(&env.data_dir), "{what}");
        assert_hold_tidy(&env, &v, &what);
        assert_eq!(v.import_recovery().unwrap(), 0, "{what}");
        // Once the other file is moved away, everything comes back exactly.
        std::fs::remove_file(&fx.root).unwrap();
        assert_eq!(v.state(&id), State::Locked, "{what}");
        v.release(&id, &mut quiet()).unwrap();
        fx.assert_restored(&before);
    }
}

/// Review of 1.3.0: a pattern whose matches cannot all be changed. The ones
/// that can are changed; the others keep their old mode, stay in the list
/// and protected, and nothing is left half done.
#[test]
fn a_pattern_change_where_some_matches_fail_keeps_those_protected() {
    let (sb, env) = sandbox("change-rule-partial");
    let letters = sb.path().join("work").join("Letters");
    std::fs::create_dir_all(&letters).unwrap();
    let a = Fixture::file(&letters, "a.docx", b"a");
    let b = Fixture::file(&letters, "b.docx", b"b");
    let (sa, sb_) = (a.snapshot(), b.snapshot());
    let mut v = Vault::create(env.clone(), PW).unwrap();
    let rule = v
        .add_rule(&letters, vec!["*.docx".into()], false, Mode::ReadOnly, "Letters")
        .unwrap();
    assert_eq!(v.rescan(&mut quiet()).len(), 2);
    let sp = safety::Special::real(&env);
    // A program has b.docx open: it cannot be hidden now.
    let held = std::fs::File::open(&b.root).unwrap();
    let results = v
        .change_rule_mode_with(&sp, &rule, &ModeChange::to(Mode::Hide), OpenItems::Skip, None, &mut quiet())
        .unwrap();
    drop(held);
    assert_eq!(results.len(), 2);
    let by_name = |v: &Vault, n: &str| v.items().iter().find(|i| i.name == n).unwrap().clone();
    let ia = by_name(&v, "a.docx");
    let ib = by_name(&v, "b.docx");
    assert_eq!(ia.mode, Mode::Hide);
    assert_eq!(ib.mode, Mode::ReadOnly);
    let failed: Vec<_> = results.iter().filter(|(_, r)| r.is_err()).collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, ib.id);
    assert!(matches!(failed[0].1, Err(Error::InUse(_))));
    assert_protected_as(&v, &ia, &a.root, "changed");
    assert_protected_as(&v, &ib, &b.root, "kept");
    assert_hold_tidy(&env, &v, "partial");
    assert!(!store::journal_exists(&env.data_dir));
    // Trying again once it is closed finishes the job.
    let again = v
        .change_rule_mode_with(&sp, &rule, &ModeChange::to(Mode::Hide), OpenItems::Skip, None, &mut quiet())
        .unwrap();
    assert!(again.iter().all(|(_, r)| r.is_ok()), "{again:?}");
    assert!(v.items().iter().all(|i| i.mode == Mode::Hide));
    let restored = v.remove_rule(&rule, true, &mut quiet());
    assert!(restored.iter().all(|(_, r)| r.is_ok()), "{restored:?}");
    a.assert_restored(&sa);
    b.snapshot_after_own_read(&sb_);
    b.assert_restored(&sb_);
}
