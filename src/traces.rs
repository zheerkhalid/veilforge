//! Clearing traces of protected items (1.2).
//!
//! Windows notes what was opened in several places. This module finds the
//! entries there that point at a protected item (the item itself or anything
//! inside it) and removes exactly those entries, nothing else:
//!
//! * shortcuts in the "Recent items" folder whose target is a protected path;
//! * the matching entries of Explorer's recent-documents list (`RecentDocs`),
//!   recognised by the item's name *and* the recent shortcut it belongs to;
//! * paths typed into Explorer's address bar (`TypedPaths`);
//! * commands typed into the Run box (`RunMRU`).
//!
//! Jump lists (the recent files a program shows on its taskbar button) are
//! stored by each program in one file of its own. A single entry cannot be
//! taken out of such a file without rewriting the program's file format, so a
//! jump list is only removed as a whole, and only when the user asks for that.
//!
//! Not handled: the thumbnail cache. Windows keeps those pictures under
//! numbers, not names, so the entries of one item cannot be found; and
//! clearing the whole cache would remove everybody else's pictures too.

use std::path::{Path, PathBuf};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
use winreg::RegKey;

/// Where to look. [`Places::real`] is this Windows account; tests point it at
/// a folder in the temp folder and a registry key of their own.
#[derive(Clone, Debug)]
pub struct Places {
    /// The "Recent items" folder.
    pub recent: Option<PathBuf>,
    /// Folders with jump-list files.
    pub jump_lists: Vec<PathBuf>,
    /// Under HKEY_CURRENT_USER: the key that has `RecentDocs`, `TypedPaths`, `RunMRU`.
    pub explorer_key: String,
}

impl Places {
    pub fn real() -> Places {
        let recent = std::env::var_os("APPDATA")
            .map(|a| PathBuf::from(a).join("Microsoft\\Windows\\Recent"));
        let jump_lists = recent
            .iter()
            .flat_map(|r| [r.join("AutomaticDestinations"), r.join("CustomDestinations")])
            .collect();
        Places {
            recent,
            jump_lists,
            explorer_key: r"Software\Microsoft\Windows\CurrentVersion\Explorer".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    RecentShortcut,
    RecentList,
    TypedPath,
    RunBox,
    JumpList,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::RecentShortcut => "Recent items",
            Kind::RecentList => "Explorer's recent documents",
            Kind::TypedPath => "Explorer address bar",
            Kind::RunBox => "Run box",
            Kind::JumpList => "Jump list of a program",
        }
    }
}

/// One entry that mentions a protected item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    pub kind: Kind,
    /// A file, or a registry key below HKEY_CURRENT_USER.
    pub location: String,
    /// The registry value name, for registry entries.
    pub value: Option<String>,
}

/// What [`clear`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub removed: usize,
    pub failed: Vec<String>,
}

impl Report {
    pub fn summary(&self) -> String {
        let mut s = match self.removed {
            0 => "No traces of protected items were found.".to_string(),
            1 => "1 trace of a protected item was removed.".to_string(),
            n => format!("{n} traces of protected items were removed."),
        };
        if !self.failed.is_empty() {
            s.push_str(&format!(
                " {} could not be removed (a program may be using it).",
                self.failed.len()
            ));
        }
        s
    }
}

fn norm(path: &str) -> String {
    let p = path.trim().trim_matches('"');
    let p = p
        .strip_prefix(r"\\?\UNC\")
        .map(|r| format!(r"\\{r}"))
        .unwrap_or_else(|| p.strip_prefix(r"\\?\").unwrap_or(p).to_string());
    p.replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Whether `text` (a path) is one of `targets` or lies inside one.
pub fn refers(text: &str, targets: &[String]) -> bool {
    let t = norm(text);
    if t.is_empty() {
        return false;
    }
    targets.iter().any(|target| {
        let g = norm(target);
        !g.is_empty() && (t == g || t.starts_with(&format!("{g}\\")))
    })
}

fn utf16_lower(text: &str) -> Vec<u8> {
    text.to_lowercase()
        .encode_utf16()
        .flat_map(|c| c.to_le_bytes())
        .collect()
}

/// Lower-cases ASCII letters in UTF-16LE data, enough to compare paths.
fn lower_utf16_bytes(data: &[u8]) -> Vec<u8> {
    data.chunks(2)
        .flat_map(|c| {
            let v = u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]);
            let v = if (b'A' as u16..=b'Z' as u16).contains(&v) {
                v + 32
            } else {
                v
            };
            v.to_le_bytes()
        })
        .collect()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

/// Whether UTF-16LE `hay` holds the path `needle` as a whole path: what
/// follows must end it (end of text) or go inside it (a backslash).
/// `C:\Docs\a` must not match `C:\Docs\abc.txt`. `hay` is read at even offsets.
fn contains_path(hay: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || hay.len() < needle.len() {
        return false;
    }
    (0..=hay.len() - needle.len()).step_by(2).any(|i| {
        hay[i..i + needle.len()] == *needle
            && match hay.get(i + needle.len()..i + needle.len() + 2) {
                None => true,
                Some(next) => next == [0, 0] || next == [b'\\', 0],
            }
    })
}

/// Every entry in `places` that mentions one of `targets` (full original paths).
pub fn find(places: &Places, targets: &[String], jump_lists: bool) -> Vec<Trace> {
    let mut out = Vec::new();
    if targets.is_empty() {
        return out;
    }
    // Recent shortcuts, by their target.
    let mut lnk_names: Vec<String> = Vec::new();
    if let Some(recent) = &places.recent {
        if let Ok(dir) = std::fs::read_dir(recent) {
            for e in dir.flatten() {
                let p = e.path();
                let is_lnk = p
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("lnk"));
                if !is_lnk || !p.is_file() {
                    continue;
                }
                if let Ok(s) = crate::standin::read(&p) {
                    if refers(&s.target.to_string_lossy(), targets) {
                        lnk_names.push(e.file_name().to_string_lossy().into_owned());
                        out.push(Trace {
                            kind: Kind::RecentShortcut,
                            location: p.to_string_lossy().into_owned(),
                            value: None,
                        });
                    }
                }
            }
        }
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    // Explorer's recent documents: the item's name and its recent shortcut.
    let names: Vec<String> = targets
        .iter()
        .filter_map(|t| Path::new(t).file_name())
        .map(|n| n.to_string_lossy().to_lowercase())
        .collect();
    let recent_docs = format!("{}\\RecentDocs", places.explorer_key);
    if let Ok(root) = hkcu.open_subkey_with_flags(&recent_docs, KEY_READ) {
        let mut keys = vec![recent_docs.clone()];
        keys.extend(root.enum_keys().flatten().map(|k| format!("{recent_docs}\\{k}")));
        for key in keys {
            let Ok(k) = hkcu.open_subkey_with_flags(&key, KEY_READ) else {
                continue;
            };
            for (value, data) in k.enum_values().flatten() {
                if value.is_empty() || !value.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let bytes = data.bytes;
                let end = bytes
                    .chunks(2)
                    .position(|c| c == [0, 0])
                    .map(|i| i * 2)
                    .unwrap_or(bytes.len());
                let first: Vec<u16> = bytes[..end]
                    .chunks(2)
                    .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]))
                    .collect();
                let name = String::from_utf16_lossy(&first).to_lowercase();
                if !names.contains(&name) {
                    continue;
                }
                let lower = lower_utf16_bytes(&bytes);
                let ascii = bytes.to_ascii_lowercase();
                let via_shortcut = lnk_names.iter().any(|l| {
                    contains(&lower[end..], &utf16_lower(l))
                        || contains(&ascii, l.to_lowercase().as_bytes())
                });
                if via_shortcut {
                    out.push(Trace {
                        kind: Kind::RecentList,
                        location: key.clone(),
                        value: Some(value),
                    });
                }
            }
        }
    }
    // Typed paths and the Run box.
    for (sub, kind) in [("TypedPaths", Kind::TypedPath), ("RunMRU", Kind::RunBox)] {
        let key = format!("{}\\{sub}", places.explorer_key);
        let Ok(k) = hkcu.open_subkey_with_flags(&key, KEY_READ) else {
            continue;
        };
        for (value, _) in k.enum_values().flatten() {
            if value.eq_ignore_ascii_case("MRUList") {
                continue;
            }
            let Ok(text) = k.get_value::<String, _>(&value) else {
                continue;
            };
            // The Run box adds "\1" after every command.
            let text = text.strip_suffix("\\1").unwrap_or(&text);
            if refers(text, targets) {
                out.push(Trace {
                    kind,
                    location: key.clone(),
                    value: Some(value),
                });
            }
        }
    }
    // Jump lists, only when asked: they can only go as a whole.
    if jump_lists {
        let needles: Vec<Vec<u8>> = targets.iter().map(|t| utf16_lower(&norm(t))).collect();
        for dir in &places.jump_lists {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for e in entries.flatten() {
                let p = e.path();
                if !p.is_file() || e.metadata().map(|m| m.len() > 64 << 20).unwrap_or(true) {
                    continue;
                }
                let Ok(bytes) = std::fs::read(&p) else {
                    continue;
                };
                let lower = lower_utf16_bytes(&bytes);
                // The UTF-16 text may start on an odd byte: look at both alignments.
                let odd = if lower.len() > 1 {
                    lower_utf16_bytes(&bytes[1..])
                } else {
                    Vec::new()
                };
                if needles
                    .iter()
                    .any(|n| contains_path(&lower, n) || contains_path(&odd, n))
                {
                    out.push(Trace {
                        kind: Kind::JumpList,
                        location: p.to_string_lossy().into_owned(),
                        value: None,
                    });
                }
            }
        }
    }
    out
}

/// Removes exactly these entries.
pub fn clear(traces: &[Trace]) -> Report {
    let mut report = Report::default();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let fail = |what: &str, e: &dyn std::fmt::Display, report: &mut Report| {
        report.failed.push(format!("{what}: {e}"));
    };
    // Files first.
    for t in traces
        .iter()
        .filter(|t| matches!(t.kind, Kind::RecentShortcut | Kind::JumpList))
    {
        match std::fs::remove_file(&t.location) {
            Ok(()) => report.removed += 1,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => fail(t.kind.label(), &e, &mut report),
        }
    }
    // Registry entries, grouped by key so that each list is rewritten once.
    let mut keys: Vec<(&str, Kind)> = traces
        .iter()
        .filter(|t| t.value.is_some())
        .map(|t| (t.location.as_str(), t.kind))
        .collect();
    keys.sort();
    keys.dedup();
    for (key, kind) in keys {
        let values: Vec<&str> = traces
            .iter()
            .filter(|t| t.location == key && t.kind == kind)
            .filter_map(|t| t.value.as_deref())
            .collect();
        let Ok(k) = hkcu.open_subkey_with_flags(key, KEY_READ | KEY_WRITE) else {
            fail(kind.label(), &"the list cannot be opened", &mut report);
            continue;
        };
        let r = match kind {
            Kind::RecentList => remove_mru_ex(&k, &values),
            Kind::RunBox => remove_mru_letters(&k, &values),
            Kind::TypedPath => remove_typed(&k, &values),
            _ => Ok(0),
        };
        match r {
            Ok(n) => report.removed += n,
            Err(e) => fail(kind.label(), &e, &mut report),
        }
    }
    report
}

/// Finds and removes in one go.
pub fn clear_for(places: &Places, targets: &[String], jump_lists: bool) -> Report {
    clear(&find(places, targets, jump_lists))
}

/// `RecentDocs`: numbered binary values and an `MRUListEx` of their numbers.
fn remove_mru_ex(k: &RegKey, values: &[&str]) -> std::io::Result<usize> {
    let mut n = 0;
    for v in values {
        if k.delete_value(v).is_ok() {
            n += 1;
        }
    }
    let gone: Vec<u32> = values.iter().filter_map(|v| v.parse().ok()).collect();
    if let Ok(list) = k.get_raw_value("MRUListEx") {
        let mut kept: Vec<u8> = Vec::new();
        for c in list.bytes.chunks(4) {
            if c.len() < 4 {
                break;
            }
            let x = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            if x == u32::MAX {
                break;
            }
            if !gone.contains(&x) {
                kept.extend_from_slice(c);
            }
        }
        kept.extend_from_slice(&u32::MAX.to_le_bytes());
        k.set_raw_value(
            "MRUListEx",
            &winreg::RegValue {
                bytes: kept,
                vtype: winreg::enums::RegType::REG_BINARY,
            },
        )?;
    }
    Ok(n)
}

/// `RunMRU`: values `a`..`z` and an `MRUList` of their letters.
fn remove_mru_letters(k: &RegKey, values: &[&str]) -> std::io::Result<usize> {
    let mut n = 0;
    for v in values {
        if k.delete_value(v).is_ok() {
            n += 1;
        }
    }
    if let Ok(list) = k.get_value::<String, _>("MRUList") {
        let kept: String = list
            .chars()
            .filter(|c| !values.iter().any(|v| v.chars().eq(std::iter::once(*c))))
            .collect();
        k.set_value("MRUList", &kept)?;
    }
    Ok(n)
}

/// `TypedPaths`: `url1`, `url2`, ... without gaps, newest first.
fn remove_typed(k: &RegKey, values: &[&str]) -> std::io::Result<usize> {
    let mut entries: Vec<(u32, String)> = k
        .enum_values()
        .flatten()
        .filter_map(|(name, _)| {
            let n = name.to_ascii_lowercase().strip_prefix("url")?.parse().ok()?;
            Some((n, name))
        })
        .collect();
    entries.sort();
    let mut kept = Vec::new();
    let mut n = 0;
    for (_, name) in &entries {
        let text: String = k.get_value(name).unwrap_or_default();
        if values.iter().any(|v| v.eq_ignore_ascii_case(name)) {
            n += 1;
        } else {
            kept.push(text);
        }
        k.delete_value(name)?;
    }
    for (i, text) in kept.iter().enumerate() {
        k.set_value(format!("url{}", i + 1), text)?;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A registry key of its own under HKCU, deleted again on drop.
    struct TestKey(String);
    impl Drop for TestKey {
        fn drop(&mut self) {
            let base = self.0.rsplit_once('\\').map(|(b, _)| b).unwrap_or(&self.0);
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(base);
        }
    }

    fn utf16z(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(|c| c.to_le_bytes())
            .collect()
    }

    #[test]
    fn jump_list_paths_match_whole_paths_only() {
        let needle = utf16_lower(&norm(r"C:\Docs\a"));
        let data = |text: &str| lower_utf16_bytes(&utf16z(text));
        assert!(contains_path(&data(r"C:\Docs\A"), &needle));
        assert!(contains_path(&data(r"c:\docs\a\inside.txt"), &needle));
        assert!(!contains_path(&data(r"C:\Docs\abc.txt"), &needle));
        assert!(!contains_path(&data(r"C:\Docs\a.txt"), &needle));
        // At the very end of the data, without a closing zero.
        let mut open = data(r"C:\Docs\a");
        open.truncate(open.len() - 2);
        assert!(contains_path(&open, &needle));
    }

    #[test]
    fn paths_match_the_item_and_what_is_inside_only() {
        let t = vec![r"C:\Work\Private".to_string(), r"D:\Notes\plan.txt".to_string()];
        assert!(refers(r"c:\work\private", &t));
        assert!(refers(r"C:\Work\Private\", &t));
        assert!(refers(r"C:\Work\Private\sub\a.docx", &t));
        assert!(refers(r"\\?\D:\Notes\PLAN.txt", &t));
        assert!(!refers(r"C:\Work\Private papers", &t));
        assert!(!refers(r"C:\Work", &t));
        assert!(!refers(r"D:\Notes\plan.txt.bak", &t));
        assert!(!refers("", &t));
    }

    /// Everything happens in a temp folder and a test key of its own; the
    /// real Recent folder and Explorer lists are never looked at.
    #[test]
    fn only_entries_that_mention_protected_items_are_removed() {
        let dir = crate::util::unique_temp_dir("traces");
        let recent = dir.join("Recent");
        let auto = recent.join("AutomaticDestinations");
        std::fs::create_dir_all(&auto).unwrap();
        let key = format!(
            r"Software\VeilForge-test-{}\Explorer",
            crate::util::hex(&crate::secret::random_array::<6>())
        );
        let _guard = TestKey(key.clone());
        let places = Places {
            recent: Some(recent.clone()),
            jump_lists: vec![auto.clone()],
            explorer_key: key.clone(),
        };
        let secret_dir = dir.join("Secret folder");
        let secret_file = dir.join("Budget 2031.xlsx");
        let other_file = dir.join("Shopping list.txt");
        let exe = std::env::current_exe().unwrap();
        // Recent shortcuts: two to protected things, one to something else.
        crate::standin::shortcut(&recent.join("Budget 2031.xlsx.lnk"), &secret_file).unwrap();
        crate::standin::shortcut(&recent.join("inside.lnk"), &secret_dir.join("a.docx")).unwrap();
        crate::standin::shortcut(&recent.join("Shopping list.txt.lnk"), &other_file).unwrap();
        let _ = exe;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        // RecentDocs: entry 0 is the protected file, 1 has the same name but
        // belongs to another shortcut, 2 is unrelated.
        let (docs, _) = hkcu.create_subkey(format!(r"{key}\RecentDocs")).unwrap();
        let entry = |name: &str, lnk: &str| {
            let mut b = utf16z(name);
            b.extend_from_slice(&[0x10, 0x00, 0x32, 0x00]);
            b.extend_from_slice(lnk.as_bytes());
            b.push(0);
            b.extend_from_slice(&utf16z(lnk));
            winreg::RegValue {
                bytes: b,
                vtype: winreg::enums::RegType::REG_BINARY,
            }
        };
        docs.set_raw_value("0", &entry("Budget 2031.xlsx", "Budget 2031.xlsx.lnk")).unwrap();
        docs.set_raw_value("1", &entry("Budget 2031.xlsx", "Budget 2031 (2).xlsx.lnk")).unwrap();
        docs.set_raw_value("2", &entry("Shopping list.txt", "Shopping list.txt.lnk")).unwrap();
        let mru: Vec<u8> = [2u32, 0, 1, u32::MAX].iter().flat_map(|x| x.to_le_bytes()).collect();
        docs.set_raw_value(
            "MRUListEx",
            &winreg::RegValue {
                bytes: mru,
                vtype: winreg::enums::RegType::REG_BINARY,
            },
        )
        .unwrap();
        let (typed, _) = hkcu.create_subkey(format!(r"{key}\TypedPaths")).unwrap();
        typed.set_value("url1", &secret_dir.to_string_lossy().to_string()).unwrap();
        typed.set_value("url2", &r"C:\Somewhere else".to_string()).unwrap();
        typed.set_value("url3", &format!("{}\\sub", secret_dir.display())).unwrap();
        typed.set_value("url4", &r"D:\Games".to_string()).unwrap();
        let (run, _) = hkcu.create_subkey(format!(r"{key}\RunMRU")).unwrap();
        run.set_value("a", &format!("{}\\1", secret_file.display())).unwrap();
        run.set_value("b", &"notepad\\1".to_string()).unwrap();
        run.set_value("MRUList", &"ab".to_string()).unwrap();
        // Jump lists: one mentions the folder (UTF-16), one does not.
        let mut jl = vec![0u8; 33];
        jl.extend_from_slice(&utf16z(&secret_dir.join("a.docx").to_string_lossy().to_uppercase()));
        std::fs::write(auto.join("1111.automaticDestinations-ms"), &jl).unwrap();
        std::fs::write(auto.join("2222.automaticDestinations-ms"), utf16z("C:\\Other\\x.txt")).unwrap();

        let targets = vec![
            secret_dir.to_string_lossy().into_owned(),
            secret_file.to_string_lossy().into_owned(),
        ];
        // Without jump lists: they are not even looked at.
        let found = find(&places, &targets, false);
        let kinds = |k: Kind| found.iter().filter(|t| t.kind == k).count();
        assert_eq!(kinds(Kind::RecentShortcut), 2, "{found:?}");
        assert_eq!(kinds(Kind::RecentList), 1, "{found:?}");
        assert_eq!(kinds(Kind::TypedPath), 2, "{found:?}");
        assert_eq!(kinds(Kind::RunBox), 1, "{found:?}");
        assert_eq!(kinds(Kind::JumpList), 0);
        let with_jl = find(&places, &targets, true);
        assert_eq!(with_jl.iter().filter(|t| t.kind == Kind::JumpList).count(), 1);

        let report = clear(&with_jl);
        assert_eq!(report.removed, 7, "{report:?}");
        assert!(report.failed.is_empty());
        // What is left is exactly the unrelated data.
        assert!(!recent.join("Budget 2031.xlsx.lnk").exists());
        assert!(!recent.join("inside.lnk").exists());
        assert!(recent.join("Shopping list.txt.lnk").exists());
        assert!(docs.get_raw_value("0").is_err());
        assert!(docs.get_raw_value("1").is_ok(), "same name, other file: kept");
        assert!(docs.get_raw_value("2").is_ok());
        let mru = docs.get_raw_value("MRUListEx").unwrap().bytes;
        let mru: Vec<u32> = mru.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        assert_eq!(mru, vec![2, 1, u32::MAX]);
        let typed_now: Vec<String> = (1..=3)
            .filter_map(|i| typed.get_value::<String, _>(format!("url{i}")).ok())
            .collect();
        assert_eq!(typed_now, vec![r"C:\Somewhere else".to_string(), r"D:\Games".to_string()]);
        assert!(run.get_value::<String, _>("a").is_err());
        assert_eq!(run.get_value::<String, _>("b").unwrap(), "notepad\\1");
        assert_eq!(run.get_value::<String, _>("MRUList").unwrap(), "b");
        assert!(!auto.join("1111.automaticDestinations-ms").exists());
        assert!(auto.join("2222.automaticDestinations-ms").exists());
        // A second run finds nothing more.
        assert!(find(&places, &targets, true).is_empty());
        assert_eq!(clear_for(&places, &targets, true).summary(), "No traces of protected items were found.");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
