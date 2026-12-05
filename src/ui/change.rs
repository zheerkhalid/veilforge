//! The "Change mode" dialog (1.3): protect items that are already in the
//! list another way, without taking them off the list.

use super::ops::{Op, Snapshot};
use super::protect::{mode_text, ProtectDlg, CARD_H};
use super::theme::{pal, semibold, Icon};
use super::widgets;
use crate::engine::change::{assess, summary, Assessment, ModeChange, OpenItems};
use crate::engine::safety::Special;
use crate::engine::SCRAMBLE_DEFAULT_MAX_FILES;
use crate::model::{Item, Kind, Mode};
use crate::util::thousands;
use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Ui};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Folders with more entries than this together get the "takes a while" note.
const SLOW_FILES: u64 = 20_000;

/// What the dialog changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Items(Vec<String>),
    /// A pattern rule: its mode, and the mode of every item it found.
    Rule { id: String, summary: String },
}

pub struct ChangeDlg {
    pub target: Target,
    pub mode: Mode,
    pub ask_hidden: bool,
    pub scramble: bool,
    pub deep: bool,
    pub open: OpenItems,
    special: Special,
}

pub enum ChangeChoice {
    Cancel,
    Start(Op),
}

/// One item and what will happen to it.
pub struct Row<'a> {
    pub item: &'a Item,
    pub what: Assessment,
}

impl ChangeDlg {
    pub fn new(target: Target, snap: &Snapshot, special: Special) -> ChangeDlg {
        let mut dlg = ChangeDlg {
            target,
            mode: Mode::Hide,
            ask_hidden: true,
            scramble: true,
            deep: true,
            open: OpenItems::LockFirst,
            special,
        };
        // Start on a mode that changes something: the first one that is not
        // what every item already has.
        let items = dlg.items(snap);
        let current: Vec<Mode> = items.iter().map(|i| i.mode).collect();
        if let Some(first) = Mode::ALL
            .iter()
            .find(|m| !current.iter().all(|c| c == *m) && dlg.allowed(**m))
        {
            dlg.mode = *first;
        }
        dlg.scramble = items
            .iter()
            .filter(|i| i.kind == Kind::Folder)
            .all(|i| i.files <= SCRAMBLE_DEFAULT_MAX_FILES);
        dlg
    }

    fn is_rule(&self) -> bool {
        matches!(self.target, Target::Rule { .. })
    }

    /// Ask on open is not offered for patterns.
    fn allowed(&self, mode: Mode) -> bool {
        !(self.is_rule() && mode == Mode::Ask)
    }

    pub fn change(&self) -> ModeChange {
        ModeChange {
            mode: self.mode,
            ask_hidden: self.ask_hidden,
            scramble: self.scramble,
            deep: self.deep,
        }
    }

    pub fn items<'a>(&self, snap: &'a Snapshot) -> Vec<&'a Item> {
        match &self.target {
            Target::Items(ids) => ids.iter().filter_map(|id| snap.item(id)).collect(),
            Target::Rule { id, .. } => snap
                .items
                .iter()
                .filter(|i| i.rule.as_deref() == Some(id.as_str()))
                .collect(),
        }
    }

    pub fn rows<'a>(&self, snap: &'a Snapshot) -> Vec<Row<'a>> {
        let change = self.change();
        self.items(snap)
            .into_iter()
            .map(|item| Row {
                item,
                what: assess(item, snap.state(&item.id), &change, &self.special),
            })
            .collect()
    }

    /// The line at the top: "12 items: 8 Hide and lock → Read only, ...".
    pub fn summary(&self, snap: &Snapshot) -> String {
        let rows = self.rows(snap);
        let pairs: Vec<(&Item, Assessment)> =
            rows.iter().map(|r| (r.item, r.what.clone())).collect();
        summary(&pairs, &self.change())
    }

    /// How many items the button will change.
    pub fn count(&self, snap: &Snapshot) -> usize {
        self.rows(snap)
            .iter()
            .filter(|r| {
                r.what == Assessment::Switch
                    || (r.what == Assessment::Open && self.open == OpenItems::LockFirst)
            })
            .count()
    }

    /// Plain sentences the user should read before starting.
    pub fn warnings(&self, snap: &Snapshot) -> Vec<String> {
        let rows = self.rows(snap);
        let changing: Vec<&Row> = rows
            .iter()
            .filter(|r| matches!(r.what, Assessment::Switch | Assessment::Open))
            .collect();
        let mut out = Vec::new();
        let change = self.change();
        if change.hides() && changing.iter().any(|r| !r.item.hides()) {
            out.push(
                "Hiding moves each item into the holding folder on its drive. Items in cloud-synced folders are left out, because the sync program would take that for a delete."
                    .to_string(),
            );
        }
        if changing.iter().any(|r| r.item.hides()) {
            out.push(
                "Hidden items come back to their place for a moment. If something else has taken one's name there meanwhile, that item is left as it is and the report says so."
                    .to_string(),
            );
        }
        if self.mode == Mode::Ask {
            out.push(
                "Ask on open leaves a stand-in shortcut with the item's name next to each item. The name stays visible: that is how the stand-in is found."
                    .to_string(),
            );
        }
        if self.mode == Mode::Invisible {
            out.push(
                "Invisible is weaker than Hide and lock: the item stays where it is with its name, and anyone who lists everything sees it."
                    .to_string(),
            );
        }
        let files: u64 = changing
            .iter()
            .filter(|r| r.item.kind == Kind::Folder)
            .map(|r| r.item.files)
            .sum();
        if files > SLOW_FILES {
            out.push(format!(
                "These folders hold {} files. Every one is unlocked and protected again, so this takes a while. You can stop after any item; the ones already done stay changed.",
                thousands(files)
            ));
        }
        out
    }

    /// What the button starts.
    pub fn op(&self) -> Op {
        let cancel = Arc::new(AtomicBool::new(false));
        let change = self.change();
        match &self.target {
            Target::Rule { id, .. } => Op::ChangeRuleMode {
                rule: id.clone(),
                change,
                open: self.open,
                cancel,
            },
            Target::Items(ids) => Op::ChangeMode {
                ids: ids.clone(),
                change,
                open: self.open,
                cancel,
            },
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, snap: &Snapshot) -> Option<ChangeChoice> {
        let p = pal(ui);
        ui.set_width(760.0);
        let mut choice = None;
        let items = self.items(snap);
        let title = match (&self.target, items.as_slice()) {
            (Target::Rule { summary, .. }, _) => format!("Change the mode of \"{summary}\""),
            (_, [one]) => format!("Change how \"{}\" is protected", one.name),
            (_, many) => format!("Change how {} items are protected", many.len()),
        };
        widgets::dialog_title(ui, &title);
        widgets::para(
            ui,
            if self.is_rule() {
                "The pattern protects new matches the new way, and every item it found so far is changed too. They stay in the list with their group."
            } else {
                "The items stay in the list with their group and date. Each one is put back as it was for a moment and protected the new way, one at a time. If anything goes wrong, it keeps its old mode."
            },
        );
        ui.add_space(4.0);

        // ---- The new mode --------------------------------------------------------
        let any_acl = items.iter().any(|i| !i.reduced) || items.is_empty();
        let card_w = (ui.available_width() - 20.0) / 3.0;
        for row in Mode::ALL.chunks(3) {
            widgets::left_row(ui, CARD_H, |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for &mode in row {
                    let (icon, title, text) = mode_text(mode);
                    let enabled = self.allowed(mode)
                        && (any_acl || matches!(mode, Mode::Hide | Mode::Invisible));
                    let now: usize = items.iter().filter(|i| i.mode == mode).count();
                    let tag = match now {
                        0 => None,
                        n if n == items.len() => Some("Current".to_string()),
                        n => Some(format!("{n} now")),
                    };
                    if ProtectDlg::mode_card(
                        ui,
                        card_w,
                        icon,
                        title,
                        text,
                        self.mode == mode,
                        enabled,
                        tag.as_deref(),
                    ) {
                        self.mode = mode;
                    }
                }
            });
            ui.add_space(8.0);
        }
        let folders = items.iter().any(|i| i.kind == Kind::Folder);
        if self.mode == Mode::Ask {
            widgets::left_row(ui, 36.0, |ui| {
                ui.label("Underneath the stand-in:");
                let current = if self.ask_hidden { 0 } else { 1 };
                if let Some(i) =
                    widgets::segmented(ui, &["Hide it (recommended)", "Lock it in place"], current)
                {
                    self.ask_hidden = i == 0;
                }
            });
        }
        if self.change().hides() && folders {
            widgets::checkbox(ui, &mut self.scramble, "Also scramble names inside folders");
        }
        if self.mode == Mode::Invisible && folders {
            widgets::checkbox(ui, &mut self.deep, "Also make everything inside folders invisible");
        }

        // ---- What will happen ----------------------------------------------------
        let rows = self.rows(snap);
        let open = rows.iter().filter(|r| r.what == Assessment::Open).count();
        ui.add_space(4.0);
        Frame::new()
            .fill(p.bg)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(self.summary(snap)).font(semibold(14.5)));
                let refused: Vec<(&str, &str)> = rows
                    .iter()
                    .filter_map(|r| match &r.what {
                        Assessment::Refused(why) => Some((r.item.name.as_str(), why.as_str())),
                        _ => None,
                    })
                    .collect();
                for (name, why) in refused.iter().take(4) {
                    ui.horizontal_top(|ui| {
                        ui.label(RichText::new(Icon::ERROR.glyph()).size(12.5).color(p.danger));
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("{name}: {why}")).size(12.5).color(p.danger),
                            )
                            .wrap(),
                        );
                    });
                }
                if refused.len() > 4 {
                    ui.label(
                        RichText::new(format!("… and {} more that cannot be changed", refused.len() - 4))
                            .size(12.5)
                            .color(p.danger),
                    );
                }
                for w in self.warnings(snap) {
                    ui.horizontal_top(|ui| {
                        ui.label(RichText::new(Icon::WARNING.glyph()).size(12.5).color(p.warn));
                        ui.add(egui::Label::new(RichText::new(w).size(12.5).color(p.muted)).wrap());
                    });
                }
            });
        if open > 0 {
            ui.add_space(4.0);
            widgets::left_row(ui, 36.0, |ui| {
                ui.label(if open == 1 {
                    "1 item is open for now:".to_string()
                } else {
                    format!("{open} items are open for now:")
                });
                let current = if self.open == OpenItems::LockFirst { 0 } else { 1 };
                if let Some(i) = widgets::segmented(
                    ui,
                    &["Lock it first, then change it", "Skip it, leave it open"],
                    current,
                ) {
                    self.open = if i == 0 {
                        OpenItems::LockFirst
                    } else {
                        OpenItems::Skip
                    };
                }
            });
        }
        ui.add_space(8.0);
        widgets::divider(ui);
        ui.add_space(8.0);

        // ---- Buttons ---------------------------------------------------------------
        let n = self.count(snap);
        let rule_changes = self.is_rule()
            && match &self.target {
                Target::Rule { id, .. } => snap
                    .rules
                    .iter()
                    .any(|r| &r.id == id && r.mode != self.mode),
                _ => false,
            };
        let ready = n > 0 || rule_changes;
        widgets::button_row(ui, |ui| {
            let label = match (n, self.is_rule()) {
                (0, true) => "Change the pattern".to_string(),
                (1, _) => "Change 1 item".to_string(),
                (n, _) => format!("Change {n} items"),
            };
            if widgets::primary_button(ui, &Icon::LOCK.with(&label), ready).clicked() {
                choice = Some(ChangeChoice::Start(self.op()));
            }
            if widgets::ghost_button(ui, "Cancel").clicked() {
                choice = Some(ChangeChoice::Cancel);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if !ready {
                    ui.label(RichText::new("Nothing to change with this choice.").color(p.muted));
                } else {
                    ui.label(
                        RichText::new("Needs no password: VeilForge is unlocked.").color(p.muted),
                    );
                }
            });
        });
        choice
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::DemoVault;
    use crate::model::State;

    fn snap() -> Snapshot {
        DemoVault::sample(1_800_000_000).snapshot()
    }

    #[test]
    fn the_dialog_starts_on_a_mode_that_changes_something_and_counts_right() {
        let snap = snap();
        let env = crate::engine::Env::sandbox(std::path::Path::new(r"D:\nowhere"));
        let hidden: Vec<String> = snap
            .items
            .iter()
            .filter(|i| i.mode == Mode::Hide && !i.reduced && snap.state(&i.id) == State::Locked)
            .map(|i| i.id.clone())
            .collect();
        assert!(hidden.len() >= 2);
        let mut dlg = ChangeDlg::new(Target::Items(hidden.clone()), &snap, Special::real(&env));
        assert_ne!(dlg.mode, Mode::Hide, "all are hidden already");
        dlg.mode = Mode::ReadOnly;
        assert_eq!(dlg.count(&snap), hidden.len());
        assert!(dlg
            .summary(&snap)
            .contains(&format!("{} Hide and lock → Read only", hidden.len())));
        dlg.mode = Mode::Hide;
        assert_eq!(dlg.count(&snap), 0);
        assert!(dlg.summary(&snap).contains("already Hide and lock, skipped"));
        match dlg.op() {
            Op::ChangeMode { ids, change, .. } => {
                assert_eq!(ids, hidden);
                assert_eq!(change.mode, Mode::Hide);
            }
            _ => panic!("a change of items"),
        }
        // Ask on open says what it leaves behind.
        dlg.mode = Mode::Ask;
        assert!(dlg.warnings(&snap).iter().any(|w| w.contains("stand-in")));
    }

    #[test]
    fn a_pattern_cannot_be_switched_to_ask_on_open() {
        let snap = snap();
        let env = crate::engine::Env::sandbox(std::path::Path::new(r"D:\nowhere"));
        let rule = snap.rules[0].clone();
        let dlg = ChangeDlg::new(
            Target::Rule {
                id: rule.id.clone(),
                summary: rule.summary(),
            },
            &snap,
            Special::real(&env),
        );
        assert!(!dlg.allowed(Mode::Ask));
        assert!(dlg.allowed(Mode::ReadOnly));
        assert!(matches!(dlg.op(), Op::ChangeRuleMode { .. }));
    }
}
