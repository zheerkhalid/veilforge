//! The "Patterns" page and the "Protect by pattern" dialog (1.2).

use super::app::{Msg, Shared};
use super::dialogs::Dialog;
use super::list::mode_color;
use super::main_view::Main;
use super::ops::{Op, RuleSpec};
use super::theme::{pal, regular, semibold, Icon};
use super::widgets;
use crate::engine::patterns;
use crate::model::Mode;
use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use std::path::PathBuf;

/// The modes a pattern can use ("ask on open" would leave a shortcut per file).
pub const PATTERN_MODES: [Mode; 5] = [
    Mode::Hide,
    Mode::Lock,
    Mode::ReadOnly,
    Mode::NoRun,
    Mode::Invisible,
];

fn short_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Hide => "Hide and lock",
        Mode::Lock => "Lock",
        Mode::ReadOnly => "Read only",
        Mode::NoRun => "Block programs",
        Mode::Invisible => "Invisible",
        Mode::Ask => "Ask on open",
    }
}

/// What the "Protect by pattern" dialog holds.
pub struct PatternDlg {
    pub folder: String,
    pub patterns: String,
    pub subfolders: bool,
    pub mode: Mode,
    pub group: String,
    /// Matches found for `counted` (folder, patterns, subfolders).
    pub count: Option<Result<(usize, bool), String>>,
    counted: String,
    pub generation: u64,
}

impl PatternDlg {
    pub fn new(folder: String) -> PatternDlg {
        PatternDlg {
            folder,
            patterns: String::new(),
            subfolders: true,
            mode: Mode::Hide,
            group: String::new(),
            count: None,
            counted: String::new(),
            generation: 0,
        }
    }

    fn key(&self) -> String {
        format!("{}|{}|{}", self.folder.trim(), self.patterns, self.subfolders)
    }

    fn spec(&self) -> RuleSpec {
        RuleSpec {
            folder: PathBuf::from(self.folder.trim()),
            patterns: patterns::split_patterns(&self.patterns),
            subfolders: self.subfolders,
            mode: self.mode,
            group: self.group.trim().to_string(),
        }
    }
}

/// Counts what a pattern would match, on a worker thread (in the demo: invented).
fn count_matches(dlg: &mut PatternDlg, sh: &Shared, ctx: &egui::Context) {
    let key = dlg.key();
    if key == dlg.counted {
        return;
    }
    dlg.counted = key;
    dlg.generation += 1;
    let spec = dlg.spec();
    if spec.patterns.is_empty() || spec.folder.as_os_str().is_empty() {
        dlg.count = None;
        return;
    }
    if sh.demo {
        let n = spec.patterns.len() * 3 + usize::from(spec.subfolders) * 4;
        dlg.count = Some(Ok((n, false)));
        return;
    }
    dlg.count = None;
    let generation = dlg.generation;
    sh.spawn(ctx, move || {
        let found = patterns::find(&spec.folder, &spec.patterns, spec.subfolders)
            .map(|f| (f.paths.len(), f.truncated))
            .map_err(|e| e.to_string());
        Msg::MatchCount(generation, found)
    });
}

pub enum PatternChoice {
    Cancel,
    Add(RuleSpec),
}

/// The dialog itself.
pub fn dialog_ui(
    dlg: &mut PatternDlg,
    ui: &mut Ui,
    sh: &mut Shared,
    groups: &[String],
) -> Option<PatternChoice> {
    let p = pal(ui);
    let ctx = ui.ctx().clone();
    let mut choice = None;
    let w = 620.0;
    ui.set_width(w);
    ui.spacing_mut().item_spacing.y = 6.0;
    widgets::dialog_title(ui, "Protect by pattern");
    widgets::para(
        ui,
        "Everything in the folder whose name matches is protected now, and new matches are protected whenever VeilForge looks again (each time it is unlocked, or with \"Look again now\").",
    );
    ui.add_space(4.0);
    widgets::caption(ui, "Folder");
    widgets::left_row(ui, 36.0, |ui| {
        widgets::text_input(ui, &mut dlg.folder, "C:\\Users\\you\\Documents", w - 120.0);
        if widgets::ghost_button(ui, &Icon::FOLDER_OPEN.with("Browse")).clicked() {
            if sh.demo || sh.shot {
                dlg.folder = "C:\\Users\\alex\\Documents\\Letters".into();
            } else if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                dlg.folder = folder.to_string_lossy().into_owned();
            }
        }
    });
    widgets::caption(ui, "Names to match (separate with ;)");
    widgets::text_input(ui, &mut dlg.patterns, "*.docx; report-*.pdf", w);
    ui.label(
        RichText::new("* stands for any characters, ? for exactly one. Upper and lower case do not matter.")
            .size(12.5)
            .color(p.faint),
    );
    widgets::checkbox(ui, &mut dlg.subfolders, "Also look in the folders inside");
    ui.add_space(2.0);
    widgets::caption(ui, "How to protect what matches");
    let labels: Vec<&str> = PATTERN_MODES.iter().map(|m| short_label(*m)).collect();
    let current = PATTERN_MODES.iter().position(|m| *m == dlg.mode).unwrap_or(0);
    if let Some(i) = widgets::segmented(ui, &labels, current) {
        dlg.mode = PATTERN_MODES[i];
    }
    widgets::left_row(ui, 36.0, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label("Group (optional):");
        widgets::text_input(ui, &mut dlg.group, "For example: Work", 180.0);
        for g in groups.iter().take(3) {
            if g.chars().count() <= 16 && widgets::chip(ui, g, None, dlg.group.trim() == g).clicked() {
                dlg.group = g.clone();
            }
        }
    });

    count_matches(dlg, sh, &ctx);
    let spec = dlg.spec();
    let (text, color) = match (&dlg.count, spec.patterns.is_empty()) {
        (_, true) => ("Type at least one pattern.".to_string(), p.faint),
        (None, false) => {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
            ("Counting…".to_string(), p.muted)
        }
        (Some(Ok((0, _))), false) => ("Nothing matches right now. New matches are protected when they appear.".to_string(), p.muted),
        (Some(Ok((n, more))), false) => (
            format!(
                "{}{n} match{} right now.",
                if *more { "More than " } else { "" },
                if *n == 1 { "" } else { "es" }
            ),
            p.ok,
        ),
        (Some(Err(e)), false) => (e.clone(), p.danger),
    };
    ui.add_space(2.0);
    ui.label(RichText::new(text).size(13.0).color(color));
    ui.add_space(8.0);
    let ready = !spec.patterns.is_empty()
        && !dlg.folder.trim().is_empty()
        && !matches!(dlg.count, Some(Err(_)));
    widgets::button_row(ui, |ui| {
        if widgets::primary_button(ui, &Icon::LOCK.with("Protect what matches"), ready).clicked() {
            choice = Some(PatternChoice::Add(spec.clone()));
        }
        if widgets::ghost_button(ui, "Cancel").clicked() {
            choice = Some(PatternChoice::Cancel);
        }
    });
    choice
}

impl Main {
    pub(super) fn patterns_ui(&mut self, ui: &mut Ui, sh: &mut Shared) {
        let p = pal(ui);
        let ctx = ui.ctx().clone();
        let (mut add, mut rescan) = (false, false);
        let mut remove: Option<(String, String, usize)> = None;
        let mut change: Option<(String, String)> = None;
        super::list::page_header(
            ui,
            "Patterns",
            "Protect files by their names, now and whenever new ones appear",
            |ui| {
                if widgets::primary_button(ui, &Icon::ADD.with("Add pattern"), true).clicked() {
                    add = true;
                }
                if widgets::ghost_button_enabled(
                    ui,
                    &Icon::REFRESH.with("Look again now"),
                    !self.snap.rules.is_empty(),
                )
                .clicked()
                {
                    rescan = true;
                }
            },
        );
        let rules = self.snap.rules.clone();
        if rules.is_empty() {
            widgets::empty_state(
                ui,
                Icon::SEARCH,
                p.muted,
                "No patterns yet",
                "A pattern such as *.docx protects every matching file in a folder, including files added later.",
            );
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                for rule in &rules {
                    let count = self.snap.rule_items(&rule.id);
                    Frame::new()
                        .fill(p.card)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 3.0;
                            widgets::left_row(ui, 26.0, |ui| {
                                ui.label(RichText::new(Icon::SEARCH.glyph()).color(p.accent));
                                ui.label(
                                    RichText::new(rule.patterns.join("; ")).font(semibold(15.5)),
                                );
                                widgets::badge(ui, rule.mode.label(), mode_color(&p, rule.mode));
                                if !rule.group.is_empty() {
                                    widgets::badge(ui, &rule.group, p.muted);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if widgets::ghost_button(ui, "Remove…").clicked() {
                                            remove = Some((rule.id.clone(), rule.summary(), count));
                                        }
                                        if widgets::ghost_button(ui, "Change mode…")
                                            .on_hover_text("Protect new matches and the items it found another way")
                                            .clicked()
                                        {
                                            change = Some((rule.id.clone(), rule.summary()));
                                        }
                                    },
                                );
                            });
                            ui.label(
                                RichText::new(format!(
                                    "In {}{}",
                                    rule.folder,
                                    if rule.subfolders { " and the folders inside" } else { "" }
                                ))
                                .size(13.0)
                                .color(p.muted),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} · added {}{}",
                                    match count {
                                        0 => "No items protected yet".to_string(),
                                        1 => "1 item protected".to_string(),
                                        n => format!("{n} items protected"),
                                    },
                                    crate::util::fmt_date(rule.created),
                                    match rule.skip.len() {
                                        0 => String::new(),
                                        n => format!(" · {n} unlocked for good and left alone"),
                                    }
                                ))
                                .font(regular(12.5))
                                .color(p.faint),
                            );
                        });
                }
            });
        if add {
            self.dialog = Some(Dialog::Pattern(Box::new(PatternDlg::new(String::new()))));
        }
        if rescan {
            self.start(&ctx, sh, Op::Rescan);
        }
        if let Some((id, summary)) = change {
            self.dialog = Some(Dialog::ChangeMode(Box::new(super::change::ChangeDlg::new(
                super::change::Target::Rule { id, summary },
                &self.snap,
                crate::engine::safety::Special::real(&sh.env),
            ))));
        }
        if let Some((id, summary, items)) = remove {
            self.dialog = Some(Dialog::RemoveRule { id, summary, items });
        }
    }
}
