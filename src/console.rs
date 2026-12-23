//! The full command line (1.2): protect, unlock, list, lock and more from a
//! console, a script or the Task Scheduler.
//!
//! The master password is never taken from the command line itself (other
//! programs can read it there). It comes from the small password window, or,
//! with `--password-stdin`, from the first line of standard input.
//!
//! Exit codes: 0 done, 1 cancelled or wrong password, 2 some items failed,
//! 3 the command was not understood, 4 nothing is set up here or a path was
//! not found.

use crate::engine::change::{Changed, ModeChange, OpenItems};
use crate::engine::{Env, Error, ProtectOptions, Vault};
use crate::model::{Mode, State};
use crate::settings::Settings;
use crate::ui::prompt::{self, PromptSpec};
use eframe::egui;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const EXIT_OK: i32 = 0;
pub const EXIT_CANCELLED: i32 = 1;
pub const EXIT_PARTLY: i32 = 2;
pub const EXIT_USAGE: i32 = 3;
pub const EXIT_NOTHING: i32 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Protect {
        paths: Vec<PathBuf>,
        mode: Mode,
        group: String,
        /// `Mode::Ask`: lock in place underneath instead of hiding.
        ask_locked: bool,
        /// Invisible folders: leave what is inside as it is.
        shallow: bool,
        /// With `--mask`: the paths are folders and these are the patterns.
        mask: Option<Vec<String>>,
        subfolders: bool,
    },
    /// Unlock for good.
    Release(Vec<PathBuf>),
    /// Protect items that are in the list another way (1.3).
    ChangeMode {
        which: Which,
        change: ModeChange,
        /// Lock items that are open for now first (otherwise they are skipped).
        lock_open: bool,
    },
    /// A missing item was renamed or moved: (old path, where it is now). (1.4)
    Found(PathBuf, PathBuf),
    /// Take missing items off the list. (1.4)
    Forget(Vec<PathBuf>),
    List,
    Status,
    /// Lock every temporarily open item again.
    LockAll,
    Rescan,
    ClearTraces { jump_lists: bool },
    Export { path: PathBuf, settings: bool },
    Import { path: PathBuf },
    /// For the uninstaller: may VeilForge be removed? Asks for the master password.
    UninstallCheck,
}

/// Which items `--change-mode` works on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Which {
    /// Items by their original path (or their stand-in's).
    pub paths: Vec<PathBuf>,
    pub all: bool,
    pub group: Option<String>,
    pub from: Option<Mode>,
    /// A pattern rule, by its folder.
    pub pattern: Option<PathBuf>,
}

fn mode_arg(text: &str) -> Result<Mode, String> {
    Mode::from_cli(text).ok_or_else(|| {
        format!(
            "Unknown mode \"{text}\". Use one of: {}.",
            Mode::ALL.map(|m| m.cli_name()).join(", ")
        )
    })
}

/// What `parse` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub command: Command,
    pub password_stdin: bool,
}

fn values_after(args: &[String], flag: &str) -> Vec<String> {
    args.iter()
        .position(|a| a.eq_ignore_ascii_case(flag))
        .map(|i| {
            args[i + 1..]
                .iter()
                .take_while(|a| !a.starts_with("--"))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn value(args: &[String], flag: &str) -> Option<String> {
    values_after(args, flag).into_iter().next()
}

/// `None` when the arguments are not a console command (the window, `--open`,
/// `--unlock` without `--for-good`, ... are handled elsewhere).
pub fn parse(args: &[String]) -> Option<Result<Parsed, String>> {
    let has = |f: &str| args.iter().any(|a| a.eq_ignore_ascii_case(f));
    let command = if has("--change-mode") {
        let Some(m) = value(args, "--mode") else {
            return Some(Err("--change-mode needs --mode, the new way to protect.".into()));
        };
        let mode = match mode_arg(&m) {
            Ok(m) => m,
            Err(e) => return Some(Err(e)),
        };
        let from = match value(args, "--from-mode").map(|m| mode_arg(&m)) {
            Some(Err(e)) => return Some(Err(e)),
            Some(Ok(m)) => Some(m),
            None => None,
        };
        let which = Which {
            paths: values_after(args, "--change-mode")
                .into_iter()
                .map(PathBuf::from)
                .collect(),
            all: has("--all"),
            group: value(args, "--group"),
            from,
            pattern: value(args, "--pattern").map(PathBuf::from),
        };
        if which.paths.is_empty()
            && !which.all
            && which.group.is_none()
            && which.from.is_none()
            && which.pattern.is_none()
        {
            return Some(Err(
                "--change-mode needs the items: paths, --all, --group <name>, --from-mode <mode> or --pattern <folder>."
                    .into(),
            ));
        }
        Command::ChangeMode {
            which,
            change: ModeChange {
                mode,
                ask_hidden: !has("--locked"),
                scramble: !has("--no-scramble"),
                deep: !has("--shallow"),
            },
            lock_open: has("--lock-open"),
        }
    } else if has("--protect") {
        let paths: Vec<PathBuf> = values_after(args, "--protect")
            .into_iter()
            .map(PathBuf::from)
            .collect();
        if paths.is_empty() {
            return Some(Err("--protect needs at least one file or folder.".into()));
        }
        let mode = match value(args, "--mode") {
            None => Mode::Hide,
            Some(m) => match Mode::from_cli(&m) {
                Some(m) => m,
                None => {
                    return Some(Err(format!(
                        "Unknown mode \"{m}\". Use one of: {}.",
                        Mode::ALL.map(|m| m.cli_name()).join(", ")
                    )))
                }
            },
        };
        let mask = value(args, "--mask").map(|m| crate::engine::patterns::split_patterns(&m));
        if mask.as_ref().is_some_and(|m| m.is_empty()) {
            return Some(Err("--mask needs a pattern, for example \"*.docx\".".into()));
        }
        Command::Protect {
            paths,
            mode,
            group: value(args, "--group").unwrap_or_default(),
            ask_locked: has("--locked"),
            shallow: has("--shallow"),
            mask,
            subfolders: has("--subfolders"),
        }
    } else if has("--unlock") && has("--for-good") {
        let paths: Vec<PathBuf> = values_after(args, "--unlock")
            .into_iter()
            .map(PathBuf::from)
            .collect();
        if paths.is_empty() {
            return Some(Err("--unlock needs a file or folder.".into()));
        }
        Command::Release(paths)
    } else if has("--found") {
        match values_after(args, "--found").as_slice() {
            [old, new] => Command::Found(PathBuf::from(old), PathBuf::from(new)),
            _ => {
                return Some(Err(
                    "--found needs two paths: where the item was, and where it is now.".into(),
                ))
            }
        }
    } else if has("--forget") {
        let paths: Vec<PathBuf> = values_after(args, "--forget")
            .into_iter()
            .map(PathBuf::from)
            .collect();
        if paths.is_empty() {
            return Some(Err("--forget needs the path of a missing item.".into()));
        }
        Command::Forget(paths)
    } else if has("--list") {
        Command::List
    } else if has("--status") {
        Command::Status
    } else if has("--lock-all") {
        Command::LockAll
    } else if has("--rescan") {
        Command::Rescan
    } else if has("--clear-traces") {
        Command::ClearTraces {
            jump_lists: has("--jump-lists"),
        }
    } else if has("--export") {
        match value(args, "--export") {
            Some(p) => Command::Export {
                path: PathBuf::from(p),
                settings: has("--with-settings"),
            },
            None => return Some(Err("--export needs a file name.".into())),
        }
    } else if has("--import") {
        match value(args, "--import") {
            Some(p) => Command::Import {
                path: PathBuf::from(p),
            },
            None => return Some(Err("--import needs a file name.".into())),
        }
    } else if has("--uninstall-check") {
        Command::UninstallCheck
    } else {
        return None;
    };
    Some(Ok(Parsed {
        command,
        password_stdin: has("--password-stdin"),
    }))
}

fn out(text: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{text}");
    let _ = o.flush();
}

/// The first line of `input` without its line break; `None` when nothing
/// (or an empty line) came in.
fn password_line(input: &mut dyn std::io::BufRead) -> Option<zeroize::Zeroizing<String>> {
    let mut line = zeroize::Zeroizing::new(String::new());
    input.read_line(&mut line).ok()?;
    let password = zeroize::Zeroizing::new(line.trim_end_matches(['\r', '\n']).to_string());
    (!password.is_empty()).then_some(password)
}

/// Reads the master password: one line of standard input, or the window.
fn open_vault(
    env: &Env,
    stdin: bool,
    heading: &str,
    text: &str,
    icon: egui::IconData,
) -> Result<(Vault, zeroize::Zeroizing<String>), i32> {
    use std::io::IsTerminal;
    // Typed into a console, the password would be shown on the screen (and
    // kept in its scroll-back): use the password window instead.
    let stdin = stdin && !std::io::stdin().is_terminal();
    if stdin {
        let Some(password) = password_line(&mut std::io::stdin().lock()) else {
            // Nothing was sent: not a wrong password, so nothing is noted.
            out("No master password came in on standard input.");
            return Err(EXIT_CANCELLED);
        };
        let result = Vault::open(env.clone(), &password);
        crate::openflow::note_attempt(&env.data_dir, &result, crate::attempts::Place::CommandLine);
        if result.as_ref().err() == Some(&Error::WrongPassword) {
            // The same growing pause as in the windows, so that a script
            // cannot try passwords any faster than a person.
            let streak = crate::attempts::Log::load(&env.data_dir).streak;
            let pause = crate::ui::start::retry_delay(streak);
            if pause > 0.0 {
                std::thread::sleep(std::time::Duration::from_secs_f32(pause));
            }
        }
        return result.map(|v| (v, password)).map_err(|e| {
            out(&e.to_string());
            if e == Error::WrongPassword {
                EXIT_CANCELLED
            } else {
                EXIT_PARTLY
            }
        });
    }
    let settings = Settings::load(&env.data_dir);
    type Slot = Option<(Vault, zeroize::Zeroizing<String>)>;
    let slot: Arc<Mutex<Slot>> = Arc::new(Mutex::new(None));
    let fill = slot.clone();
    let submit_env = env.clone();
    let ok = prompt::run(
        PromptSpec {
            title: settings.title().to_string(),
            heading: heading.to_string(),
            text: text.to_string(),
            button: "Continue".into(),
        },
        icon,
        Box::new(move |password| {
            let result = Vault::open(submit_env.clone(), password);
            crate::openflow::note_attempt(
                &submit_env.data_dir,
                &result,
                crate::attempts::Place::CommandLine,
            );
            let vault = result.map_err(|e| e.to_string())?;
            if let Ok(mut g) = fill.lock() {
                *g = Some((vault, zeroize::Zeroizing::new(password.to_string())));
            }
            Ok(String::new())
        }),
    );
    let vault = slot.lock().ok().and_then(|mut g| g.take());
    match vault {
        Some(v) if ok => Ok(v),
        _ => {
            out("Cancelled.");
            Err(EXIT_CANCELLED)
        }
    }
}

fn state_word(s: State) -> &'static str {
    match s {
        State::Locked => "locked",
        State::Open => "open",
        State::Missing => "missing",
        State::Tampered => "changed",
    }
}

/// Runs a console command. Returns the exit code.
pub fn run(parsed: Parsed, icon: egui::IconData) -> i32 {
    run_in(Env::real(), parsed, icon)
}

pub fn run_in(env: Env, parsed: Parsed, icon: egui::IconData) -> i32 {
    let stdin = parsed.password_stdin;
    if !Vault::exists(&env) {
        if parsed.command == Command::UninstallCheck {
            return EXIT_OK;
        }
        out("No master password has been set on this PC yet. Start VeilForge once to set one.");
        return EXIT_NOTHING;
    }
    // Locking never needs the password when VeilForge is running: it does it.
    if parsed.command == Command::LockAll && !stdin && crate::sys::broadcast_lock_now(true) > 0 {
        out("VeilForge was told to lock everything.");
        return EXIT_OK;
    }
    let (heading, text) = match &parsed.command {
        Command::UninstallCheck => (
            "Remove VeilForge",
            "Items may still be protected. Enter your master password to allow removing VeilForge anyway.",
        ),
        _ => (
            "VeilForge command",
            "A command was started for VeilForge. Enter your master password to let it run.",
        ),
    };
    let (mut vault, password) = match open_vault(&env, stdin, heading, text, icon) {
        Ok(v) => v,
        Err(code) => return code,
    };
    for note in vault.open_notes() {
        out(note);
    }
    let mut failures = 0usize;
    // Paths that are not in the list at all (exit code 4 when that is all).
    let mut not_found = 0usize;
    let mut quiet = |_: crate::engine::Progress| {};
    match parsed.command {
        Command::UninstallCheck => {
            out("The master password is correct.");
        }
        Command::List => {
            if vault.items().is_empty() {
                out("Nothing is protected.");
            }
            for it in vault.items() {
                out(&format!(
                    "{:<16} {:<8} {}",
                    it.mode.cli_name(),
                    state_word(vault.state(&it.id)),
                    it.original
                ));
            }
            for r in vault.rules() {
                out(&format!(
                    "pattern  {} ({} item(s), {})",
                    r.summary(),
                    vault.rule_items(&r.id),
                    r.mode.cli_name()
                ));
            }
        }
        Command::Status => {
            let mut counts = std::collections::BTreeMap::new();
            for it in vault.items() {
                *counts.entry(state_word(vault.state(&it.id))).or_insert(0usize) += 1;
            }
            out(&format!("Protected items: {}", vault.items().len()));
            for (state, n) in &counts {
                out(&format!("  {state}: {n}"));
            }
            out(&format!("Pattern rules: {}", vault.rules().len()));
            out(&format!(
                "VeilForge window running: {}",
                if crate::sys::is_running() { "yes" } else { "no" }
            ));
            if counts.contains_key("missing") || counts.contains_key("changed") {
                failures += 1;
            }
        }
        Command::LockAll => {
            let names: std::collections::HashMap<String, String> = vault
                .items()
                .iter()
                .map(|i| (i.id.clone(), i.name.clone()))
                .collect();
            let results = vault.relock_all(&mut quiet);
            if results.is_empty() {
                out("Nothing was open. Everything is locked.");
            }
            for (id, r) in results {
                let name = names.get(&id).cloned().unwrap_or_default();
                match r {
                    Ok(()) => out(&format!("locked   {name}")),
                    Err(e) => {
                        failures += 1;
                        out(&format!("FAILED   {name}: {e}"));
                    }
                }
            }
        }
        Command::Protect {
            paths,
            mode,
            group,
            ask_locked,
            shallow,
            mask,
            subfolders,
        } => match mask {
            Some(patterns) => {
                for folder in paths {
                    match vault.add_rule(&folder, patterns.clone(), subfolders, mode, &group) {
                        Ok(_) => out(&format!("pattern  {} in {}", patterns.join("; "), folder.display())),
                        Err(e) => {
                            failures += 1;
                            out(&format!("FAILED   {}: {e}", folder.display()));
                        }
                    }
                }
                failures += print_rescan(&mut vault);
            }
            None => {
                let options = ProtectOptions {
                    mode,
                    ask_hidden: !ask_locked,
                    group,
                    deep: !shallow,
                    ..Default::default()
                };
                for path in paths {
                    let path = std::path::absolute(&path).unwrap_or(path);
                    match vault.protect(&path, &options, &mut quiet) {
                        Ok(_) => out(&format!("{:<16} {}", mode.cli_name(), path.display())),
                        Err(e) => {
                            failures += 1;
                            out(&format!("FAILED   {}: {e}", path.display()));
                        }
                    }
                }
            }
        },
        Command::Found(old, new) => {
            let new = std::path::absolute(&new).unwrap_or(new);
            match find_by_path(&vault, &old) {
                None => {
                    failures += 1;
                    not_found += 1;
                    out(&format!("NOT FOUND {}: it is not in the list.", old.display()));
                }
                Some(id) => match vault.found_at(&id, &new) {
                    Ok(()) => out(&format!("found    {}", new.display())),
                    Err(e) => {
                        failures += 1;
                        out(&format!("FAILED   {}: {e}", new.display()));
                    }
                },
            }
        }
        Command::Forget(paths) => {
            for path in paths {
                let Some(id) = find_by_path(&vault, &path) else {
                    failures += 1;
                    not_found += 1;
                    out(&format!("NOT FOUND {}: it is not in the list.", path.display()));
                    continue;
                };
                match vault.forget(&id) {
                    Ok(()) => out(&format!("forgot   {}", path.display())),
                    Err(e) => {
                        failures += 1;
                        out(&format!("FAILED   {}: {e}", path.display()));
                    }
                }
            }
        }
        Command::Release(paths) => {
            for path in paths {
                let path = std::path::absolute(&path).unwrap_or(path);
                let Some(id) = find_by_path(&vault, &path) else {
                    failures += 1;
                    not_found += 1;
                    out(&format!("NOT FOUND {}: it is not in the list.", path.display()));
                    continue;
                };
                match vault.release(&id, &mut quiet) {
                    Ok(p) => out(&format!("unlocked {}", p.display())),
                    Err(e) => {
                        failures += 1;
                        out(&format!("FAILED   {}: {e}", path.display()));
                    }
                }
            }
        }
        Command::ChangeMode {
            which,
            change,
            lock_open,
        } => {
            let open = if lock_open {
                OpenItems::LockFirst
            } else {
                OpenItems::Skip
            };
            let report = |vault: &Vault, id: &str, r: &crate::engine::Result<Changed>| {
                let path = vault
                    .item(id)
                    .map(|i| i.original.clone())
                    .unwrap_or_default();
                match r {
                    Ok(Changed::Switched { from }) => out(&format!(
                        "changed  {} -> {}  {path}",
                        from.cli_name(),
                        change.mode.cli_name()
                    )),
                    Ok(Changed::Already) => out(&format!(
                        "same     already {}  {path}",
                        change.mode.cli_name()
                    )),
                    Ok(Changed::SkippedOpen) => out(&format!(
                        "skipped  open for now (add --lock-open to lock it first)  {path}"
                    )),
                    Err(e) => out(&format!("FAILED   {path}: {e}")),
                }
            };
            if let Some(folder) = &which.pattern {
                let folder = std::path::absolute(folder).unwrap_or(folder.clone());
                let key = crate::engine::safety::norm(&folder.to_string_lossy());
                let rule = vault
                    .rules()
                    .iter()
                    .find(|r| crate::engine::safety::norm(&r.folder) == key)
                    .map(|r| r.id.clone());
                match rule {
                    None => {
                        failures += 1;
                        not_found += 1;
                        out(&format!("NOT FOUND {}: no pattern for this folder.", folder.display()));
                    }
                    Some(rule) => {
                        match vault.change_rule_mode(&rule, &change, open, None, &mut quiet) {
                            Ok(results) => {
                                out(&format!("pattern  now {}  {}", change.mode.cli_name(), folder.display()));
                                for (id, r) in &results {
                                    report(&vault, id, r);
                                    failures += r.is_err() as usize;
                                }
                            }
                            Err(e) => {
                                failures += 1;
                                out(&format!("FAILED   {}: {e}", folder.display()));
                            }
                        }
                    }
                }
            } else {
                let mut ids: Vec<String> = Vec::new();
                for path in &which.paths {
                    let path = std::path::absolute(path).unwrap_or(path.clone());
                    let key = crate::engine::safety::norm(&path.to_string_lossy());
                    match vault.items().iter().find(|i| {
                        crate::engine::safety::norm(&i.original) == key
                            || i.standin
                                .as_deref()
                                .is_some_and(|s| crate::engine::safety::norm(s) == key)
                    }) {
                        Some(i) => ids.push(i.id.clone()),
                        None => {
                            failures += 1;
                            not_found += 1;
                            out(&format!("NOT FOUND {}: it is not in the list.", path.display()));
                        }
                    }
                }
                if which.paths.is_empty() {
                    ids = vault
                        .items()
                        .iter()
                        .filter(|i| which.group.as_ref().is_none_or(|g| &i.group == g))
                        .filter(|i| which.from.is_none_or(|m| i.mode == m))
                        .map(|i| i.id.clone())
                        .collect();
                    if ids.is_empty() {
                        failures += 1;
                        not_found += 1;
                        out("NOT FOUND no item in the list matches.");
                    }
                }
                for (id, r) in vault.change_many(&ids, &change, open, None, &mut quiet) {
                    report(&vault, &id, &r);
                    failures += r.is_err() as usize;
                }
            }
        }
        Command::Rescan => failures += print_rescan(&mut vault),
        Command::ClearTraces { jump_lists } => {
            let targets: Vec<String> = vault.items().iter().map(|i| i.original.clone()).collect();
            let report =
                crate::traces::clear_for(&crate::traces::Places::real(), &targets, jump_lists);
            out(&report.summary());
            failures += report.failed.len();
        }
        Command::Export { path, settings } => {
            let settings = settings
                .then(|| std::fs::read(env.data_dir.join("settings.json")).ok())
                .flatten()
                .and_then(|b| serde_json::from_slice(&b).ok());
            // Sealed with the master password the list was just opened with.
            match vault.export_list(&password, settings).and_then(|bytes| {
                crate::engine::export::write(&path, &bytes)
                    .map_err(|e| Error::Io(format!("The file could not be written: {e}")))
            }) {
                Ok(()) => out(&format!("exported {}", path.display())),
                Err(e) => {
                    failures += 1;
                    out(&format!("FAILED   {e}"));
                }
            }
        }
        Command::Import { path } => {
            let result = std::fs::read(&path)
                .map_err(|e| Error::NotFound(format!("The file cannot be read: {e}")))
                .and_then(|bytes| crate::engine::export::read(&bytes, &password))
                .and_then(|export| vault.import_list(&export));
            match result {
                Ok(done) => {
                    out(&format!(
                        "imported {} item(s) and {} pattern(s); {} were already in the list",
                        done.items, done.rules, done.known
                    ));
                    for (name, why) in &done.conflicts {
                        failures += 1;
                        out(&format!("LEFT OUT {name}: {why}"));
                    }
                }
                Err(e) => {
                    failures += 1;
                    out(&format!("FAILED   {e}"));
                }
            }
        }
    }
    if failures > 0 && failures == not_found {
        EXIT_NOTHING
    } else if failures > 0 {
        EXIT_PARTLY
    } else {
        EXIT_OK
    }
}

/// The item with this original path (or stand-in), whatever its state.
fn find_by_path(vault: &Vault, path: &std::path::Path) -> Option<String> {
    use crate::engine::safety::norm;
    let path = std::path::absolute(path).unwrap_or(path.to_path_buf());
    let key = norm(&path.to_string_lossy());
    vault
        .items()
        .iter()
        .find(|i| norm(&i.original) == key || i.standin.as_deref().is_some_and(|s| norm(s) == key))
        .map(|i| i.id.clone())
}

#[cfg(test)]
fn icon_placeholder() -> egui::IconData {
    egui::IconData::default()
}

/// Protects what the pattern rules find, one line each. Returns the failures.
fn print_rescan(vault: &mut Vault) -> usize {
    let mut failures = 0;
    let results = vault.rescan(&mut |_| {});
    if results.is_empty() {
        out("Nothing new matches the patterns.");
    }
    for (path, r) in results {
        match r {
            Ok(_) => out(&format!("protected {}", path.display())),
            Err(e) => {
                failures += 1;
                out(&format!("FAILED   {}: {e}", path.display()));
            }
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split('|').map(str::to_string).collect()
    }

    #[test]
    fn commands_are_parsed_and_passwords_never_come_from_arguments() {
        let p = parse(&args("--protect|C:\\A|D:\\B c|--mode|read-only|--group|Work"))
            .unwrap()
            .unwrap();
        assert_eq!(
            p.command,
            Command::Protect {
                paths: vec![PathBuf::from("C:\\A"), PathBuf::from("D:\\B c")],
                mode: Mode::ReadOnly,
                group: "Work".into(),
                ask_locked: false,
                shallow: false,
                mask: None,
                subfolders: false,
            }
        );
        assert!(!p.password_stdin);
        let p = parse(&args("--protect|C:\\Docs|--mask|*.docx; report-*.pdf|--subfolders|--password-stdin"))
            .unwrap()
            .unwrap();
        assert!(p.password_stdin);
        match p.command {
            Command::Protect { mode, mask, subfolders, .. } => {
                assert_eq!(mode, Mode::Hide, "hide and lock is the default");
                assert_eq!(mask.unwrap(), vec!["*.docx", "report-*.pdf"]);
                assert!(subfolders);
            }
            other => panic!("{other:?}"),
        }
        assert!(parse(&args("--protect|C:\\A|--mode|explode")).unwrap().is_err());
        assert!(parse(&args("--protect")).unwrap().is_err());
        assert_eq!(
            parse(&args("--unlock|C:\\A|--for-good")).unwrap().unwrap().command,
            Command::Release(vec![PathBuf::from("C:\\A")])
        );
        // Without --for-good, --unlock is the password window that opens an item for now.
        assert!(parse(&args("--unlock|C:\\A")).is_none());
        for (a, c) in [
            ("--list", Command::List),
            ("--status", Command::Status),
            ("--lock-all", Command::LockAll),
            ("--rescan", Command::Rescan),
            ("--uninstall-check", Command::UninstallCheck),
            ("--clear-traces|--jump-lists", Command::ClearTraces { jump_lists: true }),
        ] {
            assert_eq!(parse(&args(a)).unwrap().unwrap().command, c, "{a}");
        }
        assert!(parse(&args("--demo")).is_none());
        assert!(parse(&args("--export")).unwrap().is_err());
        // There is no flag that takes a password.
        assert!(!crate::cli::USAGE.contains("--password "));
    }

    #[test]
    fn an_empty_standard_input_is_no_password_at_all() {
        let mut empty = std::io::Cursor::new(Vec::<u8>::new());
        assert!(password_line(&mut empty).is_none(), "nothing piped in");
        let mut blank = std::io::Cursor::new(b"\r\n".to_vec());
        assert!(password_line(&mut blank).is_none());
        let mut piped = std::io::Cursor::new(b"two words \r\nnext line".to_vec());
        assert_eq!(password_line(&mut piped).unwrap().as_str(), "two words ");
    }

    #[test]
    fn commands_work_with_the_password_on_standard_input_only() {
        // Without a map there is nothing to do, and the uninstaller may go on.
        let sb = crate::engine::cleanup::SandboxGuard::new("console");
        let env = Env::sandbox(sb.path());
        let parsed = |c| Parsed {
            command: c,
            password_stdin: true,
        };
        assert_eq!(run_in(env.clone(), parsed(Command::List), icon_placeholder()), EXIT_NOTHING);
        assert_eq!(
            run_in(env, parsed(Command::UninstallCheck), icon_placeholder()),
            EXIT_OK
        );
    }
}
