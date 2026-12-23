//! `VeilForge.exe --change-mode` (1.3), run as a real program against a data
//! folder and a holding folder inside one sandbox in the temp folder
//! (`VEILFORGE_DATA` and `VEILFORGE_HOLD`). The master password goes in on
//! standard input only.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use veilforge::engine::cleanup::SandboxGuard;
use veilforge::engine::{Env, ProtectOptions, Vault};
use veilforge::model::{KdfParams, Mode, State};

const PW: &str = "cli-change-violet-41";

fn env_in(dir: &Path) -> Env {
    Env {
        data_dir: dir.join("data"),
        hold_root: Some(dir.join("hold")),
        kdf: KdfParams::TEST,
        exe: PathBuf::from(env!("CARGO_BIN_EXE_VeilForge")),
        crash_after: None,
        sandbox: true,
    }
}

/// Runs the program with these arguments and `password` on standard input.
fn run(dir: &Path, args: &[&str], password: &str) -> (i32, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_VeilForge"))
        .args(args)
        .arg("--password-stdin")
        .env("VEILFORGE_DATA", dir.join("data"))
        .env("VEILFORGE_HOLD", dir.join("hold"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program starts");
    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "{password}").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn modes(dir: &Path) -> Vec<(String, Mode, State)> {
    let v = Vault::open(env_in(dir), PW).unwrap();
    let mut all: Vec<(String, Mode, State)> = v
        .items()
        .iter()
        .map(|i| (i.name.clone(), i.mode, v.state(&i.id)))
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

#[test]
fn change_mode_from_the_command_line() {
    let sb = SandboxGuard::new("cli-change");
    let dir = sb.path().to_path_buf();
    let work = dir.join("work");
    let letters = work.join("Letters");
    std::fs::create_dir_all(&letters).unwrap();
    let files: Vec<(PathBuf, &[u8])> = vec![
        (work.join("a.txt"), b"alpha"),
        (work.join("b.txt"), b"bravo"),
        (work.join("c.txt"), b"charlie"),
        (work.join("d.txt"), b"delta"),
        (letters.join("one.docx"), b"one"),
        (letters.join("two.docx"), b"two"),
    ];
    for (p, bytes) in &files {
        std::fs::write(p, bytes).unwrap();
    }
    {
        let mut v = Vault::create(env_in(&dir), PW).unwrap();
        let group = |g: &str, mode| ProtectOptions {
            group: g.into(),
            ..ProtectOptions::mode(mode)
        };
        for (p, g, m) in [
            (&files[0].0, "Bank", Mode::Hide),
            (&files[1].0, "Bank", Mode::Hide),
            (&files[2].0, "", Mode::Hide),
            (&files[3].0, "", Mode::Lock),
        ] {
            v.protect(p, &group(g, m), &mut |_| {}).unwrap();
        }
        v.add_rule(&letters, vec!["*.docx".into()], false, Mode::Hide, "")
            .unwrap();
        assert_eq!(v.rescan(&mut |_| {}).len(), 2);
    }
    let path = |n: usize| files[n].0.to_string_lossy().into_owned();

    // Only the hidden items of the group "Bank".
    let (code, text) = run(
        &dir,
        &["--change-mode", "--group", "Bank", "--from-mode", "hide", "--mode", "read-only"],
        PW,
    );
    assert_eq!(code, 0, "{text}");
    assert_eq!(text.matches("changed  hide -> read-only").count(), 2, "{text}");
    let m = modes(&dir);
    assert_eq!(m[0].1, Mode::ReadOnly);
    assert_eq!(m[1].1, Mode::ReadOnly);
    assert_eq!(m[2].1, Mode::Hide);
    assert_eq!(std::fs::read(&files[0].0).unwrap(), b"alpha", "read only can be read");

    // One item by its path; one that is not in the list.
    let (code, text) = run(&dir, &["--change-mode", &path(2), "--mode", "lock"], PW);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("changed  hide -> lock"), "{text}");
    let (code, text) = run(
        &dir,
        &["--change-mode", &work.join("nope.txt").to_string_lossy(), "--mode", "lock"],
        PW,
    );
    assert_eq!(code, 4, "{text}");

    // Items open for now are skipped unless --lock-open is given.
    {
        let mut v = Vault::open(env_in(&dir), PW).unwrap();
        let id = v.items().iter().find(|i| i.name == "d.txt").unwrap().id.clone();
        v.open_temporarily(&id, &mut |_| {}).unwrap();
    }
    let (code, text) = run(&dir, &["--change-mode", &path(3), "--mode", "invisible"], PW);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("skipped  open for now"), "{text}");
    assert!(modes(&dir).iter().any(|(n, m, s)| n == "d.txt" && *m == Mode::Lock && *s == State::Open));
    let (code, text) = run(
        &dir,
        &["--change-mode", &path(3), "--mode", "invisible", "--lock-open"],
        PW,
    );
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("changed  lock -> invisible"), "{text}");

    // Already in that mode: said so, nothing done.
    let (code, text) = run(&dir, &["--change-mode", &path(3), "--mode", "invisible"], PW);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("same     already invisible"), "{text}");

    // A pattern and what it found.
    let (code, text) = run(
        &dir,
        &["--change-mode", "--pattern", &letters.to_string_lossy(), "--mode", "lock"],
        PW,
    );
    assert_eq!(code, 0, "{text}");
    assert_eq!(text.matches("changed  hide -> lock").count(), 2, "{text}");
    {
        let v = Vault::open(env_in(&dir), PW).unwrap();
        assert_eq!(v.rules()[0].mode, Mode::Lock);
    }
    let (code, text) = run(
        &dir,
        &["--change-mode", "--pattern", &letters.to_string_lossy(), "--mode", "ask"],
        PW,
    );
    assert_eq!(code, 2, "ask is refused for patterns: {text}");

    // A wrong password changes nothing.
    let before = modes(&dir);
    let (code, _) = run(&dir, &["--change-mode", "--all", "--mode", "hide"], "not it");
    assert_eq!(code, 1);
    assert_eq!(modes(&dir), before);
    // Wrong usage.
    let (code, _) = run(&dir, &["--change-mode", "--all"], PW);
    assert_eq!(code, 3);

    // Everything to Hide and lock, then back exactly as it was.
    let (code, text) = run(&dir, &["--change-mode", "--all", "--mode", "hide"], PW);
    assert_eq!(code, 0, "{text}");
    assert!(modes(&dir).iter().all(|(_, m, s)| *m == Mode::Hide && *s == State::Locked));
    for (p, _) in &files {
        assert!(!p.exists(), "{} is hidden", p.display());
    }
    let report = veilforge::cli::restore_all(env_in(&dir), PW).unwrap();
    assert!(report.failed.is_empty(), "{report:?}");
    for (p, bytes) in &files {
        assert_eq!(&std::fs::read(p).unwrap(), bytes);
    }
}

#[test]
fn a_renamed_item_is_found_and_a_deleted_one_forgotten() {
    let sb = SandboxGuard::new("cli-found");
    let dir = sb.path().to_path_buf();
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (old, new, gone) = (
        work.join("a.txt"),
        work.join("renamed.txt"),
        work.join("b.txt"),
    );
    std::fs::write(&old, b"alpha").unwrap();
    std::fs::write(&gone, b"bravo").unwrap();
    {
        let mut v = Vault::create(env_in(&dir), PW).unwrap();
        let lock = ProtectOptions {
            mode: Mode::Lock,
            ..Default::default()
        };
        v.protect(&old, &lock, &mut |_| {}).unwrap();
        let id = v.protect(&gone, &lock, &mut |_| {}).unwrap();
        v.open_temporarily(&id, &mut |_| {}).unwrap();
    }
    std::fs::rename(&old, &new).unwrap();
    std::fs::remove_file(&gone).unwrap();
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let (old, new, gone) = (text(&old), text(&new), text(&gone));

    assert_eq!(run(&dir, &["--found", &old], PW).0, 3, "needs two paths");
    assert_eq!(run(&dir, &["--found", &old, &new], "wrong password").0, 1);
    let (code, out) = run(&dir, &["--found", &old, &new], PW);
    assert_eq!(code, 0, "{out}");
    // It is there again, so it is not forgotten.
    let (code, out) = run(&dir, &["--forget", &new], PW);
    assert_ne!(code, 0, "{out}");
    let (code, out) = run(&dir, &["--forget", &gone], PW);
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        modes(&dir),
        vec![("renamed.txt".to_string(), Mode::Lock, State::Locked)]
    );
    let (code, out) = run(&dir, &["--unlock", &new, "--for-good"], PW);
    assert_eq!(code, 0, "{out}");
    assert_eq!(std::fs::read(&new).unwrap(), b"alpha");
}
