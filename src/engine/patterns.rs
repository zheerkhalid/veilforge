//! Pattern rules (1.2): "protect every `*.docx` in this folder".
//!
//! A rule is remembered in the map. Every file or folder it matches is
//! protected as an ordinary item (so it can be opened, locked again and
//! restored like any other), marked with the rule's id. Looking again (a
//! "rescan", also done when VeilForge is unlocked) protects matches that are
//! new since the last look. An item of a rule that is unlocked for good is
//! remembered as an exception, so that the next rescan leaves it alone.

use super::{hold, safety, win, Error, Progress, ProtectOptions, Result, Vault, Verdict};
use crate::model::{Mode, Rule};
use std::path::{Path, PathBuf};

/// A rescan protects at most this many new matches per rule at once.
pub const MATCH_LIMIT: usize = 10_000;

/// Splits what the user typed ("*.docx; report-*.pdf") into patterns.
pub fn split_patterns(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in text.split([';', ',', '\n', '|']) {
        let p = p.trim().trim_matches('"').trim();
        if p.is_empty() || p.contains(['\\', '/', ':']) {
            continue;
        }
        if !out.iter().any(|o| o.eq_ignore_ascii_case(p)) {
            out.push(p.to_string());
        }
    }
    out
}

/// `*` matches any run of characters (also none), `?` exactly one; no case.
pub fn wildcard(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn matches_any(patterns: &[String], name: &str) -> bool {
    patterns.iter().any(|p| wildcard(p, name))
}

/// What a look into a folder found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub paths: Vec<PathBuf>,
    /// More than [`MATCH_LIMIT`] matched; only the first ones are listed.
    pub truncated: bool,
}

/// Every file or folder below `folder` whose name matches. A matching folder
/// is taken as a whole (not looked into). Links are never followed, holding
/// folders and VeilForge's own stand-ins are skipped, and folders that cannot
/// be read (for example a locked one) are passed over.
pub fn find(folder: &Path, patterns: &[String], subfolders: bool) -> Result<Found> {
    let mut found = Found::default();
    if patterns.is_empty() {
        return Ok(found);
    }
    let top = win::list(folder).map_err(|e| {
        Error::NotFound(format!(
            "The folder \"{}\" cannot be read: {e}",
            win::plain(folder)
        ))
    })?;
    let mut stack: Vec<(PathBuf, Vec<win::Entry>)> = vec![(folder.to_path_buf(), top)];
    while let Some((dir, entries)) = stack.pop() {
        for e in entries {
            if e.stat.is_link()
                || e.name.eq_ignore_ascii_case(hold::HOLD_NAME)
                || e.name.eq_ignore_ascii_case(hold::LEGACY_HOLD_NAME)
            {
                continue;
            }
            let path = dir.join(&e.name);
            if matches_any(patterns, &e.name) {
                if is_standin(&path) {
                    continue;
                }
                if found.paths.len() >= MATCH_LIMIT {
                    found.truncated = true;
                    return Ok(found);
                }
                found.paths.push(path);
            } else if subfolders && e.stat.is_dir() {
                if let Ok(inner) = win::list(&path) {
                    stack.push((path, inner));
                }
            }
        }
    }
    found.paths.sort();
    Ok(found)
}

/// Why a rule may not hide what it finds in `folder`: in a cloud-synced
/// folder every new match would be moved away at the next look, without
/// anybody seeing a warning, and the sync program would take that for a
/// delete (and may delete it from the cloud and the user's other devices).
pub fn cloud_refusal(sp: &safety::Special, folder: &Path, mode: Mode) -> Option<String> {
    if mode != Mode::Hide {
        return None;
    }
    let cloud = safety::in_cloud_folder(sp, &folder.to_string_lossy())
        || win::attributes(folder)
            .map(|a| safety::looks_cloud_synced(folder, a))
            .unwrap_or(false);
    cloud.then(|| {
        "This folder is synced to the cloud. Hiding what a pattern finds there would look like a delete to the sync program, every time a new file matches. Choose Lock or Read only for this folder."
            .to_string()
    })
}

fn is_standin(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
        && crate::standin::read(path)
            .ok()
            .and_then(|s| crate::standin::id_of(&s))
            .is_some()
}

impl Vault {
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// How many items in the list came from this rule.
    pub fn rule_items(&self, id: &str) -> usize {
        self.items
            .iter()
            .filter(|i| i.rule.as_deref() == Some(id))
            .count()
    }

    /// Remembers a new rule (nothing is protected yet: call [`Vault::rescan`]).
    pub fn add_rule(
        &mut self,
        folder: &Path,
        patterns: Vec<String>,
        subfolders: bool,
        mode: Mode,
        group: &str,
    ) -> Result<String> {
        if patterns.is_empty() {
            return Err(Error::Refused(
                "Type at least one pattern, for example *.docx".into(),
            ));
        }
        if mode == Mode::Ask {
            return Err(Error::Refused(
                "\"Ask on open\" cannot be used for patterns: it would leave a shortcut for every file. Choose another way to protect them."
                    .into(),
            ));
        }
        let folder = safety::canonical(folder);
        if !win::is_dir(&folder) {
            return Err(Error::NotFound(format!(
                "\"{}\" is not a folder.",
                win::plain(&folder)
            )));
        }
        let pre = safety::precheck_with(
            &self.env,
            &safety::Special::real(&self.env),
            &folder,
            &[],
            0,
        );
        if pre.verdict == Verdict::Refuse {
            return Err(Error::Refused(pre.refusal.unwrap_or_default()));
        }
        if let Some(why) = cloud_refusal(&safety::Special::real(&self.env), &folder, mode) {
            return Err(Error::Refused(why));
        }
        let _lock = self.enter()?;
        let text = folder.to_string_lossy().into_owned();
        let id = crate::util::hex(&crate::secret::random_array::<8>());
        self.rules.push(Rule {
            id: id.clone(),
            folder: win::plain(Path::new(&text)),
            patterns,
            subfolders,
            mode,
            group: group.trim().to_string(),
            created: crate::util::now(),
            skip: Vec::new(),
        });
        if !group.trim().is_empty() && !self.groups.iter().any(|g| g == group.trim()) {
            self.groups.push(group.trim().to_string());
        }
        self.save(self.items.clone())?;
        Ok(id)
    }

    /// Forgets a rule. With `release`, every item it found is unlocked for
    /// good first; otherwise they stay protected as ordinary items.
    pub fn remove_rule(
        &mut self,
        id: &str,
        release: bool,
        progress: &mut dyn FnMut(Progress),
    ) -> Vec<(String, Result<PathBuf>)> {
        let ids: Vec<String> = self
            .items
            .iter()
            .filter(|i| i.rule.as_deref() == Some(id))
            .map(|i| i.id.clone())
            .collect();
        let mut results = Vec::new();
        if release {
            for item in ids {
                let r = self.release(&item, progress);
                results.push((item, r));
            }
        }
        if results.iter().all(|(_, r)| r.is_ok()) {
            if let Ok(_lock) = self.enter() {
                self.rules.retain(|r| r.id != id);
                let mut items = self.items.clone();
                for i in items.iter_mut() {
                    if i.rule.as_deref() == Some(id) {
                        i.rule = None;
                    }
                }
                if let Err(e) = self.save(items) {
                    results.push((String::new(), Err(e)));
                }
            }
        }
        results
    }

    /// What a rule would protect right now (new matches only).
    pub fn rule_preview(&self, rule: &Rule) -> Result<Found> {
        let mut found = find(Path::new(&rule.folder), &rule.patterns, rule.subfolders)?;
        found.paths.retain(|p| self.is_new_match(rule, p));
        Ok(found)
    }

    /// Not in the list yet, not unlocked for good, and not inside an item
    /// the list already protects (an item that is open for now, for
    /// example): that one is protected with its folder, and would only be
    /// refused again at every look.
    fn is_new_match(&self, rule: &Rule, path: &Path) -> bool {
        let key = safety::norm(&path.to_string_lossy());
        !self
            .items
            .iter()
            .any(|i| safety::within(&key, &safety::norm(&i.original)))
            && !rule.skip.iter().any(|s| safety::norm(s) == key)
    }

    /// Looks again with every rule and protects what is new. Returns one
    /// line per new match: its path and the new item's id or the error.
    pub fn rescan(&mut self, progress: &mut dyn FnMut(Progress)) -> Vec<(PathBuf, Result<String>)> {
        let _ = self.refresh();
        let rules = self.rules.clone();
        let mut out = Vec::new();
        let special = safety::Special::real(&self.env);
        for rule in rules {
            // A rule made with 1.2.0 may hide in a cloud-synced folder: say
            // so once per look and leave the new matches alone.
            if let Some(why) = cloud_refusal(&special, Path::new(&rule.folder), rule.mode) {
                if !self.rule_preview(&rule).map(|f| f.paths.is_empty()).unwrap_or(true) {
                    out.push((PathBuf::from(&rule.folder), Err(Error::Refused(why))));
                }
                continue;
            }
            let found = match self.rule_preview(&rule) {
                Ok(f) => f,
                // The folder is gone or unreadable right now: nothing to do.
                Err(_) => continue,
            };
            let options = ProtectOptions {
                mode: rule.mode,
                group: rule.group.clone(),
                rule: Some(rule.id.clone()),
                ..Default::default()
            };
            let total = found.paths.len() as u64;
            for (n, path) in found.paths.into_iter().enumerate() {
                let name = path
                    .file_name()
                    .map(|x| x.to_string_lossy().into_owned())
                    .unwrap_or_default();
                progress(Progress {
                    done: n as u64,
                    total,
                    what: name,
                });
                let r = self.protect(&path, &options, &mut |_| {});
                out.push((path, r));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_match_like_explorer() {
        assert!(wildcard("*.docx", "Budget 2031.DOCX"));
        assert!(!wildcard("*.docx", "Budget.docx.txt"));
        assert!(wildcard("report-*.pdf", "report-March.pdf"));
        assert!(!wildcard("report-*.pdf", "my report-March.pdf"));
        assert!(wildcard("photo?.jpg", "photo1.jpg"));
        assert!(!wildcard("photo?.jpg", "photo12.jpg"));
        assert!(wildcard("*", "anything"));
        assert!(wildcard("a*b*c", "aXXbYYc"));
        assert!(!wildcard("a*b*c", "aXXbYY"));
        assert!(wildcard("بەڵگە*", "بەڵگەنامە.txt"));
        assert!(wildcard("**.txt", ".txt"));
    }

    #[test]
    fn rules_never_hide_in_cloud_synced_folders() {
        let dir = crate::util::unique_temp_dir("cloudrule");
        let synced = dir.join("OneDrive");
        std::fs::create_dir_all(synced.join("Letters")).unwrap();
        let sp = safety::Special {
            cloud: vec![synced.clone()],
            ..Default::default()
        };
        let letters = synced.join("Letters");
        assert!(cloud_refusal(&sp, &letters, Mode::Hide).is_some());
        for mode in [Mode::Lock, Mode::ReadOnly, Mode::NoRun, Mode::Invisible] {
            assert!(cloud_refusal(&sp, &letters, mode).is_none(), "{mode:?}");
        }
        assert!(cloud_refusal(&sp, &dir, Mode::Hide).is_none(), "not synced");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn patterns_are_split_cleaned_and_deduplicated() {
        assert_eq!(
            split_patterns(" *.docx; report-*.pdf ,*.DOCX\n\"*.xlsx\";;C:\\x\\*.txt"),
            vec!["*.docx", "report-*.pdf", "*.xlsx"]
        );
        assert!(split_patterns(" ; ").is_empty());
    }
}
