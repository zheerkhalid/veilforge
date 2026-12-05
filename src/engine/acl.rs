//! The Lock-mode ACL.
//!
//! A locked item gets a *protected* DACL (no inheritance from the parent) with
//! two entries:
//!
//! * deny Everyone: every file right except READ_CONTROL, WRITE_DAC,
//!   SYNCHRONIZE and FILE_READ_ATTRIBUTES (so: no read, write, append, list,
//!   traverse, execute, extended attributes, write-attributes, delete,
//!   delete-child, take-ownership);
//! * allow the current user: READ_CONTROL | WRITE_DAC | SYNCHRONIZE |
//!   FILE_READ_ATTRIBUTES, which is exactly what VeilForge needs to see that
//!   the lock is still there and to take it off again, whoever the owner is.
//!
//! For a folder every child gets the same DACL (set child by child, links are
//! skipped), because "bypass traverse checking" would otherwise let a program
//! open a child by its full path. The DACL each child had is recorded first.
//! The owner is never changed.

use super::{win, Error, Result};
use crate::model::{Extra, Item, Mode};
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

const DENY_MASK: u32 = 0x0009_017F;
const UNDO_MASK: u32 = 0x0016_0080;

/// The DACL of a locked item in SDDL, in the spelling Windows reports it.
pub fn lock_sddl() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    S.get_or_init(|| {
        let raw = format!(
            "D:P(D;;0x{DENY_MASK:x};;;WD)(A;;0x{UNDO_MASK:x};;;{})",
            win::user_sid()
        );
        win::canonical_dacl(&raw).unwrap_or(raw)
    })
}

/// A DACL that gives the current user full control (used to open a holding
/// folder for listing, and by the test clean-up).
pub fn open_sddl() -> String {
    format!("D:P(A;;FA;;;{})", win::user_sid())
}

pub fn is_locked(path: &Path) -> bool {
    win::get_sddl(path, false)
        .map(|s| s == lock_sddl())
        .unwrap_or(false)
}

pub fn acl_error(path: &Path, e: std::io::Error) -> Error {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if e.raw_os_error() == Some(win::ERROR_ACCESS_DENIED) {
        Error::NeedsElevation(format!(
            "Windows does not let this account change the permissions of \"{name}\". Administrator rights are needed for this item."
        ))
    } else if matches!(
        e.raw_os_error(),
        Some(win::ERROR_FILE_NOT_FOUND) | Some(win::ERROR_PATH_NOT_FOUND)
    ) {
        Error::NotFound(format!("\"{name}\" was not found."))
    } else {
        Error::Io(format!(
            "The permissions of \"{name}\" could not be changed: {e}"
        ))
    }
}

/// Sets a DACL and reads it back to make sure it is what was asked for.
pub fn set_verified(path: &Path, sddl: &str) -> Result<()> {
    win::set_dacl(path, sddl).map_err(|e| acl_error(path, e))?;
    let now = win::get_sddl(path, false).map_err(|e| acl_error(path, e))?;
    let want = dacl_part(sddl);
    if now != want && win::canonical_dacl(want).ok().as_deref() != Some(now.as_str()) {
        return Err(Error::Io(format!(
            "The permissions of \"{}\" did not take effect.",
            win::plain(path)
        )));
    }
    Ok(())
}

/// The `D:...` part of an SDDL string (drops `O:` / `G:` and any `S:` part).
pub fn dacl_part(sddl: &str) -> &str {
    let start = sddl.find("D:").unwrap_or(0);
    let rest = &sddl[start..];
    match rest.find("S:") {
        // "S:" can only start a SACL when it follows a ')' or the flags.
        Some(i) if i > 0 && !rest[..i].ends_with(';') => &rest[..i],
        _ => rest,
    }
}

/// Locks every child of `dir` (deepest first; `dir` itself is the caller's job).
pub fn lock_children(dir: &Path, tick: &mut dyn FnMut()) -> Result<()> {
    let entries = win::list(dir).map_err(|e| acl_error(dir, e))?;
    for e in entries {
        if e.stat.is_link() {
            continue;
        }
        let child = dir.join(&e.name);
        if e.stat.is_dir() {
            lock_children(&child, tick)?;
        }
        win::set_dacl(&child, lock_sddl()).map_err(|err| acl_error(&child, err))?;
        tick();
    }
    Ok(())
}

/// Gives every child of `dir` its recorded DACL back, top-down. `dir` itself
/// must already be unlocked.
pub fn unlock_children(dir: &Path, extra: &Extra, tick: &mut dyn FnMut()) -> Result<()> {
    let special: HashMap<&str, &str> = extra
        .child_acls
        .iter()
        .map(|c| (c.path.as_str(), c.sddl.as_str()))
        .collect();
    unlock_level(dir, "", extra, &special, tick)
}

fn unlock_level(
    dir: &Path,
    rel: &str,
    extra: &Extra,
    special: &HashMap<&str, &str>,
    tick: &mut dyn FnMut(),
) -> Result<()> {
    let entries = win::list(dir).map_err(|e| acl_error(dir, e))?;
    for e in entries {
        if e.stat.is_link() {
            continue;
        }
        let child = dir.join(&e.name);
        let child_rel = if rel.is_empty() {
            e.name.clone()
        } else {
            format!("{rel}\\{}", e.name)
        };
        let fallback = if e.stat.is_dir() {
            extra.acl_dir.as_str()
        } else {
            extra.acl_file.as_str()
        };
        let sddl = special.get(child_rel.as_str()).copied().unwrap_or(fallback);
        if !sddl.is_empty() {
            win::set_dacl(&child, sddl).map_err(|err| acl_error(&child, err))?;
        }
        tick();
        if e.stat.is_dir() {
            unlock_level(&child, &child_rel, extra, special, tick)?;
        }
    }
    Ok(())
}

// --------------------------------------------------------------------------------------
// "Read only" and "No running programs" (1.2)
//
// These modes keep the item's own permissions and put ONE deny entry for
// Everyone in front of them: on folders inheritable, so that what is inside
// (and what is added later) gets it too. Every child that exists gets the
// entry explicitly as well, on top of the permissions it already had, because
// Windows does not push a changed entry down to existing children by itself.
// Unlocking puts back the recorded permissions, exactly as for Lock.
// --------------------------------------------------------------------------------------

/// Write data / add file, append / add sub-folder, write extended attributes,
/// delete child, write attributes, delete. Reading, listing, running and the
/// rights VeilForge needs to undo it (READ_CONTROL, WRITE_DAC) stay.
pub const READONLY_MASK: u32 = 0x0001_0156;
/// FILE_EXECUTE: what Windows checks before it starts a program or loads a library.
pub const NORUN_MASK: u32 = 0x0000_0020;

/// The deny entry a mode adds, for a folder or a file (`None` for other modes).
pub fn deny_ace(mode: Mode, folder: bool) -> Option<String> {
    match mode {
        // On a folder the entry also applies to the folder itself (no new
        // entries, no deleting or renaming of the folder) and is inherited by
        // files and folders inside.
        Mode::ReadOnly => Some(format!(
            "(D;{};0x{READONLY_MASK:x};;;WD)",
            if folder { "OICI" } else { "" }
        )),
        // "Execute" on a folder means "traverse": the entry is inherit-only so
        // that it reaches the files inside but never the folders themselves.
        Mode::NoRun => Some(format!(
            "(D;{};0x{NORUN_MASK:x};;;WD)",
            if folder { "OIIO" } else { "" }
        )),
        _ => None,
    }
}

/// Every spelling Windows may report for this mode's entry (explicit and
/// inherited, on files and folders), canonical.
fn our_aces(mode: Mode) -> Vec<String> {
    let mask = match mode {
        Mode::ReadOnly => READONLY_MASK,
        Mode::NoRun => NORUN_MASK,
        _ => return Vec::new(),
    };
    ["", "OICI", "OIIO", "ID", "OICIID", "OIIOID", "CI", "CIID", "OI", "OIID"]
        .iter()
        .flat_map(|flags| {
            // Both spellings: as written by us, and as Windows writes it back.
            let raw = format!("(D;{flags};0x{mask:x};;;WD)");
            let canon = win::canonical_dacl(&format!("D:{raw}"))
                .ok()
                .and_then(|c| c.strip_prefix("D:").map(str::to_string));
            std::iter::once(raw).chain(canon)
        })
        .collect()
}

/// Splits the ACE list of a `D:` string into (flags, entries).
fn split_aces(dacl: &str) -> (String, Vec<String>) {
    let body = dacl.strip_prefix("D:").unwrap_or(dacl);
    let start = body.find('(').unwrap_or(body.len());
    let flags = body[..start].to_string();
    let mut aces = Vec::new();
    let mut depth = 0usize;
    let mut cur = String::new();
    for c in body[start..].chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                cur.push(c);
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    aces.push(std::mem::take(&mut cur));
                }
            }
            _ if depth > 0 => cur.push(c),
            _ => {}
        }
    }
    (flags, aces)
}

/// The DACL without this mode's entry (explicit or inherited).
pub fn strip_deny(dacl: &str, mode: Mode) -> String {
    let ours = our_aces(mode);
    let (flags, aces) = split_aces(dacl_part(dacl));
    let kept: Vec<String> = aces
        .into_iter()
        .filter(|a| !ours.iter().any(|o| o.eq_ignore_ascii_case(a)))
        .collect();
    format!("D:{flags}{}", kept.concat())
}

/// `dacl` with this mode's entry in front (where explicit deny entries go).
pub fn with_deny(dacl: &str, mode: Mode, folder: bool) -> String {
    let Some(ace) = deny_ace(mode, folder) else {
        return dacl_part(dacl).to_string();
    };
    let clean = strip_deny(dacl, mode);
    let (flags, aces) = split_aces(&clean);
    if flags.contains("NO_ACCESS_CONTROL") {
        // No DACL at all means "everyone may do everything": keep that, minus ours.
        let flags = flags.replace("NO_ACCESS_CONTROL", "");
        let all = if folder { "(A;OICI;FA;;;WD)" } else { "(A;;FA;;;WD)" };
        return format!("D:{flags}{ace}{all}");
    }
    format!("D:{flags}{ace}{}", aces.concat())
}

/// The DACL an item of a deny mode carries while protected, canonical.
pub fn deny_target(it: &Item) -> String {
    let raw = with_deny(&it.saved.sddl, it.mode, it.kind == crate::model::Kind::Folder);
    win::canonical_dacl(&raw).unwrap_or(raw)
}

/// Whether a deny-mode item still carries exactly its protected DACL.
pub fn has_deny(path: &Path, it: &Item) -> bool {
    win::get_sddl(path, false)
        .map(|now| now == deny_target(it))
        .unwrap_or(false)
}

/// Adds the mode's deny entry to every child of `dir` (deepest first), on top
/// of the permissions each child has now. Links are skipped.
pub fn deny_children(dir: &Path, mode: Mode, tick: &mut dyn FnMut()) -> Result<()> {
    let entries = win::list(dir).map_err(|e| acl_error(dir, e))?;
    for e in entries {
        if e.stat.is_link() {
            continue;
        }
        let child = dir.join(&e.name);
        if e.stat.is_dir() {
            deny_children(&child, mode, tick)?;
        }
        let now = win::get_sddl(&child, false).map_err(|err| acl_error(&child, err))?;
        win::set_dacl(&child, &with_deny(&now, mode, e.stat.is_dir()))
            .map_err(|err| acl_error(&child, err))?;
        tick();
    }
    Ok(())
}

/// Gives every child of a deny-mode folder its recorded DACL back. A child that
/// was added while it was protected (no recorded DACL of its kind) only loses
/// the entry it inherited.
pub fn undeny_children(dir: &Path, extra: &Extra, mode: Mode, tick: &mut dyn FnMut()) -> Result<()> {
    let special: HashMap<&str, &str> = extra
        .child_acls
        .iter()
        .map(|c| (c.path.as_str(), c.sddl.as_str()))
        .collect();
    undeny_level(dir, "", extra, &special, mode, tick)
}

fn undeny_level(
    dir: &Path,
    rel: &str,
    extra: &Extra,
    special: &HashMap<&str, &str>,
    mode: Mode,
    tick: &mut dyn FnMut(),
) -> Result<()> {
    let entries = win::list(dir).map_err(|e| acl_error(dir, e))?;
    for e in entries {
        if e.stat.is_link() {
            continue;
        }
        let child = dir.join(&e.name);
        let child_rel = if rel.is_empty() {
            e.name.clone()
        } else {
            format!("{rel}\\{}", e.name)
        };
        let fallback = if e.stat.is_dir() {
            extra.acl_dir.as_str()
        } else {
            extra.acl_file.as_str()
        };
        let sddl = special.get(child_rel.as_str()).copied().unwrap_or(fallback);
        if sddl.is_empty() {
            let now = win::get_sddl(&child, false).map_err(|err| acl_error(&child, err))?;
            let clean = strip_deny(&now, mode);
            if clean != now {
                win::set_dacl(&child, &clean).map_err(|err| acl_error(&child, err))?;
            }
        } else {
            win::set_dacl(&child, sddl).map_err(|err| acl_error(&child, err))?;
        }
        tick();
        if e.stat.is_dir() {
            undeny_level(&child, &child_rel, extra, special, mode, tick)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deny_entries_are_added_in_front_and_stripped_again() {
        let me = win::user_sid();
        let base = format!("D:AI(A;;FA;;;{me})(A;ID;FA;;;SY)");
        let ro = with_deny(&base, Mode::ReadOnly, true);
        assert!(ro.starts_with("D:AI(D;OICI;0x10156;;;WD)(A;;FA;"), "{ro}");
        // Adding twice does not stack.
        assert_eq!(with_deny(&ro, Mode::ReadOnly, true), ro);
        let canon = win::canonical_dacl(&ro).unwrap();
        assert_eq!(
            win::canonical_dacl(&strip_deny(&canon, Mode::ReadOnly)).unwrap(),
            win::canonical_dacl(&base).unwrap()
        );
        // An inherited copy is stripped too; somebody else's deny entry is not.
        let inherited = format!("D:(D;ID;0x20;;;WD)(D;;0x20;;;BG)(A;;FA;;;{me})");
        let canon = win::canonical_dacl(&inherited).unwrap();
        let stripped = win::canonical_dacl(&strip_deny(&canon, Mode::NoRun)).unwrap();
        assert!(!stripped.contains(";;;WD)"), "{stripped}");
        assert!(stripped.contains(";;;BG)"), "{stripped}");
        let file = with_deny(&format!("D:(A;;FA;;;{me})"), Mode::NoRun, false);
        assert!(file.starts_with("D:(D;;0x20;;;WD)"), "{file}");
        let folder = with_deny(&format!("D:P(A;OICI;FA;;;{me})"), Mode::NoRun, true);
        assert!(folder.starts_with("D:P(D;OIIO;0x20;;;WD)"), "{folder}");
        // A missing DACL ("everyone may do everything") stays open, minus the entry.
        let open = with_deny("D:NO_ACCESS_CONTROL", Mode::ReadOnly, false);
        assert_eq!(open, "D:(D;;0x10156;;;WD)(A;;FA;;;WD)");
        assert!(deny_ace(Mode::Lock, true).is_none());
    }

    #[test]
    fn dacl_part_strips_owner_group_and_sacl() {
        assert_eq!(
            dacl_part("O:BAG:SYD:PAI(A;;FA;;;SY)(A;;FA;;;BA)"),
            "D:PAI(A;;FA;;;SY)(A;;FA;;;BA)"
        );
        assert_eq!(
            dacl_part("O:BAG:SYD:(A;;FA;;;SY)S:(ML;;NW;;;LW)"),
            "D:(A;;FA;;;SY)"
        );
        assert_eq!(dacl_part("D:P(A;;FA;;;S-1-5-18)"), "D:P(A;;FA;;;S-1-5-18)");
    }

    #[test]
    fn lock_dacl_is_protected_and_keeps_the_undo_rights() {
        let s = lock_sddl();
        assert!(s.starts_with("D:P"), "{s}");
        assert!(s.contains(";;;WD)"), "{s}");
        assert!(s.contains(win::user_sid()), "{s}");
        // The deny entry must not take away what the undo needs.
        assert_eq!(DENY_MASK & UNDO_MASK, 0);
    }
}
