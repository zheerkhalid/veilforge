//! The list of protected items: searchable, sortable, with a details panel
//! and a bar for acting on several items at once.

use super::app::Shared;
use super::dialogs::{ConfirmAction, Dialog};
use super::main_view::{Filter, Main, SortCol};
use super::ops::Op;
use super::theme::{pal, regular, semibold, Icon, Palette};
use super::widgets;
use crate::engine::Vault;
use crate::model::{Item, Kind, Mode, State};
use crate::util::{fmt_date, fmt_datetime, human_size, thousands};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense,
    Stroke, Ui,
};

const ROW_H: f32 = 46.0;

pub fn state_color(p: &Palette, state: State) -> Color32 {
    match state {
        State::Locked => p.ok,
        State::Open => p.warn,
        State::Missing | State::Tampered => p.danger,
    }
}

pub fn mode_color(p: &Palette, mode: Mode) -> Color32 {
    match mode {
        Mode::Lock => p.muted,
        Mode::Hide => p.accent,
        Mode::Ask => p.info,
        Mode::ReadOnly => p.ok,
        Mode::NoRun => p.warn,
        Mode::Invisible => p.faint,
    }
}

/// One plain sentence about how an item is protected.
pub fn mode_sentence(item: &Item) -> &'static str {
    match (item.mode, item.ask_hidden) {
        (Mode::Lock, _) => "Locked in place: it is still visible, but opening it says \"access denied\".",
        (Mode::Hide, _) => "Hidden: moved out of its folder into the holding folder under a random name.",
        (Mode::Ask, true) => "Asks for the password on open: a stand-in with the same name is in its place, and the real item is hidden.",
        (Mode::Ask, false) => "Asks for the password on open: a stand-in with the same name sits next to it, and the real item is locked in place.",
        (Mode::ReadOnly, _) => "Read only: it can be opened and copied, but nothing in it can be changed, added, renamed or deleted.",
        (Mode::NoRun, _) => "Programs blocked: everything can be used as usual, but programs inside cannot be started.",
        (Mode::Invisible, _) => "Invisible: still in its place and usable by its path, but File Explorer and Windows Search leave it out. Weaker than hiding.",
    }
}

fn kind_text(item: &Item) -> String {
    match item.kind {
        Kind::File => "File".to_string(),
        Kind::Folder => format!(
            "Folder · {} file{}",
            thousands(item.files),
            if item.files == 1 { "" } else { "s" }
        ),
    }
}

/// The folder an item lives in (its path without the last part).
fn parent_of(original: &str) -> &str {
    match original.rfind('\\') {
        // Keep the backslash of a drive root ("D:\").
        Some(2) => &original[..3],
        Some(i) => &original[..i],
        None => original,
    }
}

/// When a temporarily open item is protected again, in plain words.
pub fn relock_sentence(idle_minutes: u32, on_session_lock: bool) -> String {
    let idle = match idle_minutes {
        0 => None,
        1 => Some("after 1 minute without keyboard or mouse activity".to_string()),
        60 => Some("after 1 hour without keyboard or mouse activity".to_string()),
        n => Some(format!(
            "after {n} minutes without keyboard or mouse activity"
        )),
    };
    let session = on_session_lock.then_some("when Windows locks, sleeps or you sign out");
    let end = "when you exit VeilForge";
    match (idle, session) {
        (Some(a), Some(b)) => format!("On its own {a}, {b}, and {end}. Or with \"Lock again\"."),
        (Some(a), None) => format!("On its own {a}, and {end}. Or with \"Lock again\"."),
        (None, Some(b)) => format!("On its own {b}, and {end}. Or with \"Lock again\"."),
        (None, None) => {
            "Only when you choose \"Lock again\" or \"Lock all\": the automatic timers are switched off in Settings."
                .to_string()
        }
    }
}

fn count_text(n: usize) -> String {
    if n == 1 {
        "1 item".to_string()
    } else {
        format!("{n} items")
    }
}

struct Columns {
    name: f32,
    location: f32,
    mode: f32,
    state: f32,
    size: f32,
    date: f32,
}

/// Checkbox 40 + tile 44 on the left, quick action 44 + padding on the right.
const LEFT: f32 = 84.0;
const RIGHT: f32 = 52.0;

impl Columns {
    fn for_width(width: f32) -> Columns {
        let mut c = Columns {
            name: 0.0,
            location: 0.0,
            mode: 116.0,
            state: 140.0,
            size: 84.0,
            date: 104.0,
        };
        let mut rest = width - LEFT - RIGHT - c.mode - c.state - c.size - c.date;
        if rest < 380.0 {
            rest += c.date;
            c.date = 0.0;
        }
        if rest < 380.0 {
            // No room for the location column.
            if rest < 200.0 {
                rest += c.size;
                c.size = 0.0;
            }
            c.name = rest.max(120.0);
        } else {
            c.name = (rest * 0.44).max(180.0);
            c.location = rest - c.name;
        }
        c
    }
}

impl Main {
    fn matches(&self, item: &Item, needle: &str) -> bool {
        let state = self.state_of(&item.id);
        let filter_ok = match &self.filter {
            Filter::All => true,
            Filter::Group(g) => &item.group == g,
            Filter::NoGroup => item.group.is_empty(),
            Filter::Open => state == State::Open,
            Filter::Problems => matches!(state, State::Missing | State::Tampered),
        };
        filter_ok
            && (needle.is_empty()
                || item.name.to_lowercase().contains(needle)
                || item.original.to_lowercase().contains(needle)
                || item.group.to_lowercase().contains(needle))
    }

    fn visible_items(&self) -> Vec<Item> {
        let needle = self.search.trim().to_lowercase();
        let mut list: Vec<Item> = self
            .snap
            .items
            .iter()
            .filter(|i| self.matches(i, &needle))
            .cloned()
            .collect();
        let (col, asc) = self.sort;
        let state_rank = |s: State| match s {
            State::Missing => 0,
            State::Tampered => 1,
            State::Open => 2,
            State::Locked => 3,
        };
        list.sort_by(|a, b| {
            let by_name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
            let ord = match col {
                SortCol::Name => by_name(),
                SortCol::Location => a.original.to_lowercase().cmp(&b.original.to_lowercase()),
                SortCol::Mode => a.mode.label().cmp(b.mode.label()).then_with(by_name),
                SortCol::State => state_rank(self.state_of(&a.id))
                    .cmp(&state_rank(self.state_of(&b.id)))
                    .then_with(by_name),
                SortCol::Size => a.size.cmp(&b.size).then_with(by_name),
                SortCol::Date => a.locked_at.cmp(&b.locked_at).then_with(by_name),
            };
            if asc {
                ord
            } else {
                ord.reverse()
            }
        });
        list
    }

    // ----------------------------------------------------------------------------------
    // Actions
    // ----------------------------------------------------------------------------------

    fn names_of(&self, ids: &[String]) -> String {
        match ids {
            [one] => self
                .snap
                .item(one)
                .map(|i| format!("\"{}\"", i.name))
                .unwrap_or_else(|| "this item".into()),
            many => count_text(many.len()),
        }
    }

    /// Unlock permanently, after a confirmation that says what will happen.
    pub(super) fn ask_release(&mut self, ctx: &egui::Context, sh: &mut Shared, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        if !sh.settings.confirm_unlock {
            self.start(ctx, sh, Op::Release(ids));
            return;
        }
        let what = self.names_of(&ids);
        self.dialog = Some(Dialog::Confirm {
            title: "Unlock permanently?".into(),
            text: format!(
                "VeilForge will stop protecting {what}. Everything is restored exactly as it was: the same place, the same name, the same permissions, attributes and dates. Any stand-in shortcut is removed. You can protect it again at any time."
            ),
            button: "Unlock permanently".into(),
            danger: false,
            action: ConfirmAction::Release(ids),
        });
    }

    fn ask_unlock_all(&mut self) {
        let ids: Vec<String> = self
            .snap
            .items
            .iter()
            .filter(|i| self.state_of(&i.id) == State::Locked)
            .map(|i| i.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        self.dialog = Some(Dialog::Confirm {
            title: "Unlock everything for now?".into(),
            text: format!(
                "{} will be back in {} original place and open to anyone using this Windows account, until you choose \"Lock all\" or VeilForge locks them again automatically. To stop protecting everything for good, use \"Panic restore\" on the Health check page instead.",
                count_text(ids.len()),
                if ids.len() == 1 { "its" } else { "their" },
            ),
            button: "Unlock all for now".into(),
            danger: false,
            action: ConfirmAction::OpenTemp(ids),
        });
    }

    /// The items an action from the keyboard works on: the ticked ones, or
    /// else the one whose details are shown.
    pub(super) fn acting_on(&self) -> Vec<String> {
        if !self.checked.is_empty() {
            // In list order, so that the report reads like the list.
            self.visible_items()
                .iter()
                .map(|i| i.id.clone())
                .filter(|id| self.checked.contains(id))
                .chain(
                    self.snap
                        .items
                        .iter()
                        .filter(|i| self.checked.contains(&i.id))
                        .map(|i| i.id.clone()),
                )
                .fold(Vec::new(), |mut v, id| {
                    if !v.contains(&id) {
                        v.push(id);
                    }
                    v
                })
        } else {
            self.selected.iter().cloned().collect()
        }
    }

    /// Ticks exactly the items the search and the filter show (Ctrl+A):
    /// items ticked earlier under another filter are unticked, so that an
    /// action never reaches items the user cannot see.
    pub(super) fn select_all_shown(&mut self) {
        self.checked = self.visible_items().iter().map(|i| i.id.clone()).collect();
    }

    /// Ticks exactly the items for which `keep` is true.
    fn select_where(&mut self, keep: impl Fn(&Item) -> bool) {
        self.checked = self
            .snap
            .items
            .iter()
            .filter(|i| keep(i))
            .map(|i| i.id.clone())
            .collect();
    }

    /// Opens "Change mode" for these items (needs VeilForge unlocked, which
    /// it is whenever this window shows the list).
    pub(super) fn ask_change_mode(&mut self, sh: &mut Shared, ids: Vec<String>) {
        if ids.is_empty() {
            sh.toast(
                "Select items first: tick them, or Ctrl+click and Shift+click rows.",
                false,
            );
            return;
        }
        self.dialog = Some(Dialog::ChangeMode(Box::new(
            super::change::ChangeDlg::new(
                super::change::Target::Items(ids),
                &self.snap,
                crate::engine::safety::Special::real(&sh.env),
            ),
        )));
    }

    /// A row was clicked: Ctrl ticks or unticks it, Shift ticks the rows from
    /// the last clicked one, a plain click shows its details.
    fn row_clicked(&mut self, id: String, modifiers: egui::Modifiers, visible: &[Item]) {
        if modifiers.shift {
            let at = |x: &str| visible.iter().position(|i| i.id == x);
            let from = self.anchor.as_deref().and_then(at).or_else(|| {
                self.selected.as_deref().and_then(at)
            });
            match (from, at(&id)) {
                (Some(a), Some(b)) => {
                    let (lo, hi) = (a.min(b), a.max(b));
                    if !modifiers.command {
                        self.checked.clear();
                    }
                    for i in &visible[lo..=hi] {
                        self.checked.insert(i.id.clone());
                    }
                }
                _ => {
                    self.checked.insert(id.clone());
                    self.anchor = Some(id);
                }
            }
            return;
        }
        if modifiers.command {
            // The row whose details are open joins the selection first.
            if self.checked.is_empty() {
                if let Some(sel) = self.selected.clone() {
                    if sel != id {
                        self.checked.insert(sel);
                    }
                }
            }
            if !self.checked.remove(&id) {
                self.checked.insert(id.clone());
            }
            self.anchor = Some(id);
            return;
        }
        self.selected = if self.selected.as_deref() == Some(id.as_str()) {
            None
        } else {
            Some(id.clone())
        };
        self.anchor = Some(id);
        self.group_edit = None;
    }

    pub(super) fn ask_group(&mut self, ids: Vec<String>) {
        let current = match ids.as_slice() {
            [one] => self.snap.item(one).map(|i| i.group.clone()),
            _ => None,
        };
        self.dialog = Some(Dialog::Group {
            ids,
            name: current.unwrap_or_default(),
            focus: true,
        });
    }

    /// The most useful single action for an item in this state.
    fn quick_action(&mut self, ctx: &egui::Context, sh: &mut Shared, id: &str) {
        match self.state_of(id) {
            State::Locked => self.start(ctx, sh, Op::OpenTemp(vec![id.to_string()])),
            State::Open => self.start(ctx, sh, Op::Relock(vec![id.to_string()])),
            State::Tampered => self.start(ctx, sh, Op::Repair(vec![id.to_string()])),
            // Nothing VeilForge can do alone: the details say what the user can.
            State::Missing => {
                self.selected = Some(id.to_string());
                self.group_edit = None;
            }
        }
    }

    /// A missing item was renamed or moved: look for it on its drive.
    fn find_missing(&mut self, ctx: &egui::Context, sh: &mut Shared, id: &str) {
        self.start(
            ctx,
            sh,
            Op::Find {
                id: id.to_string(),
                cancel: Default::default(),
            },
        );
    }

    /// "Take off the list", after saying what that means for this item.
    pub(super) fn ask_forget(&mut self, id: &str) {
        let Some(item) = self.snap.item(id) else {
            return;
        };
        let mut text = format!(
            "VeilForge forgets \"{}\" and how it was protected. No file is deleted or changed. Do this only when the item is really gone.",
            item.name
        );
        if !std::path::Path::new(&item.volume).exists() {
            text.push_str(&format!(
                "\n\nIts drive ({}) is not connected right now. Connect it first: the item is probably still there.",
                item.volume
            ));
        } else if item.uses_acl() && item.open_since.is_none() {
            text.push_str("\n\nIf it was only renamed or moved, it is still locked where it is now, and nothing could unlock it any more after this. Use \"Look for it\" first. If it is in the Recycle Bin, restore it first.");
        }
        self.dialog = Some(Dialog::Confirm {
            title: "Take it off the list?".into(),
            text,
            button: "Take off the list".into(),
            danger: true,
            action: ConfirmAction::Forget(item.id.clone()),
        });
    }

    // ----------------------------------------------------------------------------------
    // The page
    // ----------------------------------------------------------------------------------

    pub(super) fn items_ui(&mut self, ui: &mut Ui, sh: &mut Shared) {
        let p = pal(ui);
        let ctx = ui.ctx().clone();
        let visible = self.visible_items();
        let total = self.snap.items.len();
        let total_size: u64 = self.snap.items.iter().map(|i| i.size).sum();
        let open = self.open_count();

        let subtitle = if total == 0 {
            "Nothing is protected yet".to_string()
        } else {
            let mut s = format!("{} · {}", count_text(total), human_size(total_size));
            if open > 0 {
                s.push_str(&format!(" · {open} temporarily open"));
            }
            s
        };
        let narrow = ui.available_width() < 760.0;
        let (mut add_files, mut add_folder, mut lock_all, mut unlock_all) =
            (false, false, false, false);
        page_header(ui, "Protected items", &subtitle, |ui| {
            if widgets::primary_button(ui, &Icon::NEW_FOLDER.with("Add folder"), true)
                .on_hover_text("Choose folders to lock or hide")
                .clicked()
            {
                add_folder = true;
            }
            if widgets::primary_button(ui, &Icon::ADD.with("Add files"), true)
                .on_hover_text("Choose files to lock or hide")
                .clicked()
            {
                add_files = true;
            }
            if total > 0 && !narrow {
                if widgets::ghost_button_enabled(ui, &Icon::LOCK.with("Lock all"), open > 0)
                    .on_hover_text("Lock every temporarily open item again")
                    .on_disabled_hover_text("Nothing is open right now")
                    .clicked()
                {
                    lock_all = true;
                }
                if widgets::ghost_button(ui, &Icon::UNLOCK.with("Unlock all"))
                    .on_hover_text("Unlock every item for now (asks first)")
                    .clicked()
                {
                    unlock_all = true;
                }
            }
        });
        if add_files || add_folder {
            self.pick_and_offer(&ctx, sh, add_folder);
        }
        if lock_all {
            self.start(&ctx, sh, Op::RelockAll);
        }
        if unlock_all {
            self.ask_unlock_all();
        }

        // Wrong master passwords typed while the user was away: told once.
        if let Some(text) = self.attempt_notice.clone() {
            let mut dismiss = false;
            let mut show_log = false;
            Frame::new()
                .fill(p.warn.gamma_multiply(0.12))
                .stroke(Stroke::new(1.0_f32, p.warn.gamma_multiply(0.5)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(Icon::WARNING.glyph()).color(p.warn));
                        let room = (ui.available_width() - 190.0).max(120.0);
                        ui.vertical(|ui| {
                            ui.set_width(room);
                            ui.add_space(5.0);
                            widgets::text(ui, &text, 13.5, false, p.text);
                            ui.add_space(3.0);
                        });
                        if widgets::ghost_button(ui, "See the log").clicked() {
                            show_log = true;
                        }
                        if widgets::ghost_button(ui, "OK").clicked() {
                            dismiss = true;
                        }
                    });
                });
            ui.add_space(2.0);
            if show_log {
                self.tab = super::main_view::Tab::Settings;
                self.attempt_log = None;
                self.settings_at_end = true;
            }
            if dismiss || show_log {
                self.attempt_notice = None;
            }
        }

        if total == 0 {
            self.first_items_state(ui, sh);
            return;
        }

        // ---- Filter chips -----------------------------------------------------------
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if widgets::chip(ui, "All", Some(total), self.filter == Filter::All).clicked() {
                self.filter = Filter::All;
            }
            let groups = self.snap.groups.clone();
            // Leave room for the two state chips on the right.
            let mut room = ui.available_width() - 250.0;
            for g in &groups {
                let n = self.snap.items.iter().filter(|i| &i.group == g).count();
                room -= 60.0 + g.chars().count() as f32 * 7.5;
                if room < 0.0 {
                    break;
                }
                let filter = Filter::Group(g.clone());
                if widgets::chip(ui, g, Some(n), self.filter == filter)
                    .on_hover_text(format!("Items in the group \"{g}\""))
                    .clicked()
                {
                    self.filter = filter;
                }
            }
            let ungrouped = self
                .snap
                .items
                .iter()
                .filter(|i| i.group.is_empty())
                .count();
            if !groups.is_empty()
                && ungrouped > 0
                && room > 90.0
                && widgets::chip(
                    ui,
                    "No group",
                    Some(ungrouped),
                    self.filter == Filter::NoGroup,
                )
                .clicked()
            {
                self.filter = Filter::NoGroup;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let problems = self.snap.problem_count();
                if widgets::chip(
                    ui,
                    "Problems",
                    Some(problems),
                    self.filter == Filter::Problems,
                )
                .on_hover_text(
                    "Items that are missing or whose protection was changed from outside",
                )
                .clicked()
                {
                    self.filter = Filter::Problems;
                }
                if widgets::chip(ui, "Open now", Some(open), self.filter == Filter::Open)
                    .on_hover_text("Items that are temporarily unlocked")
                    .clicked()
                {
                    self.filter = Filter::Open;
                }
                self.select_menu(ui);
            });
        });
        ui.add_space(2.0);

        if visible.is_empty() {
            if !self.search.trim().is_empty() {
                let text = format!(
                    "Nothing matches \"{}\". Search looks at names, locations and groups.",
                    self.search.trim()
                );
                widgets::empty_state(ui, Icon::SEARCH, p.muted, "No matches", &text);
                ui.vertical_centered(|ui| {
                    if widgets::ghost_button(ui, "Clear search").clicked() {
                        self.search.clear();
                    }
                });
            } else {
                let (title, text) = match &self.filter {
                    Filter::Open => (
                        "Nothing is open",
                        "Every protected item is locked right now.",
                    ),
                    Filter::Problems => (
                        "No problems",
                        "Every item is where VeilForge left it, with its protection in place.",
                    ),
                    _ => ("Nothing to show", "No item matches this filter."),
                };
                widgets::empty_state(ui, Icon::SHIELD, p.ok, title, text);
                ui.vertical_centered(|ui| {
                    if widgets::ghost_button(ui, "Show all items").clicked() {
                        self.filter = Filter::All;
                    }
                });
            }
            return;
        }

        // ---- Table ------------------------------------------------------------------
        let batch_bar = !self.checked.is_empty();
        let table_height = ui.available_height() - if batch_bar { 58.0 } else { 0.0 };
        let mut quick: Option<String> = None;
        let mut menu_action: Option<(u8, String)> = None;
        Frame::new()
            .fill(p.card)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(6, 6))
            .show(ui, |ui| {
                ui.set_height(table_height - 14.0);
                ui.set_width(ui.available_width());
                let width = ui.available_width();
                let cols = Columns::for_width(width);
                self.table_header(ui, &cols, &visible);
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut clicked: Option<String> = None;
                let mut toggled: Option<String> = None;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show_rows(ui, ROW_H, visible.len(), |ui, range| {
                        for item in &visible[range] {
                            let state = self.state_of(&item.id);
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
                            let is_selected = self.selected.as_deref() == Some(item.id.as_str());
                            let is_checked = self.checked.contains(&item.id);
                            if is_selected || is_checked {
                                ui.painter().rect_filled(
                                    rect.shrink2(vec2(0.0, 1.0)),
                                    CornerRadius::same(8),
                                    p.selected,
                                );
                            } else if resp.hovered() {
                                ui.painter().rect_filled(
                                    rect.shrink2(vec2(0.0, 1.0)),
                                    CornerRadius::same(8),
                                    p.hover,
                                );
                            }
                            // Checkbox
                            let cb = Rect::from_min_size(rect.min, vec2(40.0, ROW_H));
                            let cb_resp =
                                ui.interact(cb, ui.id().with(("cb", &item.id)), Sense::click());
                            widgets::paint_checkbox(ui, cb, Some(is_checked), cb_resp.hovered());
                            if cb_resp.clicked() {
                                toggled = Some(item.id.clone());
                            }
                            // Tile
                            let mut x = rect.left() + 44.0;
                            let tile = Rect::from_center_size(
                                pos2(x + 16.0, rect.center().y),
                                vec2(30.0, 30.0),
                            );
                            widgets::kind_tile(ui, tile, &item.name, item.kind == Kind::Folder);
                            x += 40.0;
                            let cell = |x: f32, w: f32| {
                                Rect::from_min_max(
                                    pos2(x, rect.top()),
                                    pos2(x + w - 12.0, rect.bottom()),
                                )
                            };
                            let cut = widgets::text_in(
                                ui,
                                cell(x, cols.name),
                                &item.name,
                                semibold(14.5),
                                p.text,
                            );
                            if cut && resp.hovered() {
                                resp.clone().on_hover_text(&item.name);
                            }
                            x += cols.name;
                            if cols.location > 0.0 {
                                widgets::text_in(
                                    ui,
                                    cell(x, cols.location),
                                    parent_of(&item.original),
                                    regular(13.5),
                                    p.muted,
                                );
                                x += cols.location;
                            }
                            widgets::paint_badge(
                                ui,
                                cell(x, cols.mode),
                                item.mode.label(),
                                mode_color(&p, item.mode),
                            );
                            x += cols.mode;
                            widgets::paint_badge(
                                ui,
                                cell(x, cols.state),
                                state.label(),
                                state_color(&p, state),
                            );
                            x += cols.state;
                            if cols.size > 0.0 {
                                widgets::text_in_right(
                                    ui,
                                    cell(x, cols.size),
                                    &human_size(item.size),
                                    regular(13.5),
                                    p.text,
                                );
                                x += cols.size + 12.0;
                            }
                            if cols.date > 0.0 {
                                widgets::text_in(
                                    ui,
                                    cell(x, cols.date - 12.0),
                                    &fmt_date(item.locked_at),
                                    regular(13.5),
                                    p.muted,
                                );
                            }
                            // Quick action at the end of the row.
                            let (icon, tip) = match state {
                                State::Locked => (Icon::UNLOCK, "Unlock temporarily"),
                                State::Open => (Icon::LOCK, "Lock again"),
                                State::Tampered => (Icon::REPAIR, "Repair"),
                                State::Missing => (Icon::HELP, "What can be done about it"),
                            };
                            let act = Rect::from_center_size(
                                pos2(rect.right() - 26.0, rect.center().y),
                                vec2(32.0, 32.0),
                            );
                            let act_resp = ui
                                .interact(act, ui.id().with(("act", &item.id)), Sense::click())
                                .on_hover_text(tip);
                            if act_resp.hovered() {
                                ui.painter()
                                    .rect_filled(act, CornerRadius::same(8), p.border);
                            }
                            ui.painter().text(
                                act.center(),
                                egui::Align2::CENTER_CENTER,
                                icon.glyph(),
                                regular(15.0),
                                if act_resp.hovered() { p.text } else { p.muted },
                            );
                            if act_resp.clicked() {
                                quick = Some(item.id.clone());
                            } else if resp.clicked() {
                                clicked = Some(item.id.clone());
                            }
                            resp.context_menu(|ui| {
                                ui.set_min_width(210.0);
                                let entries: &[(u8, &str)] = match state {
                                    State::Locked => &[
                                        (0, "Unlock temporarily"),
                                        (7, "Open in File Explorer\tCtrl+E"),
                                        (6, "Change mode…\tCtrl+M"),
                                        (2, "Unlock permanently…"),
                                        (4, "Set group…"),
                                        (5, "Show details"),
                                    ],
                                    State::Open => &[
                                        (1, "Lock again"),
                                        (7, "Open in File Explorer\tCtrl+E"),
                                        (6, "Change mode…\tCtrl+M"),
                                        (2, "Unlock permanently…"),
                                        (4, "Set group…"),
                                        (5, "Show details"),
                                    ],
                                    State::Tampered => &[
                                        (3, "Repair"),
                                        (6, "Change mode…\tCtrl+M"),
                                        (2, "Unlock permanently…"),
                                        (5, "Show details"),
                                    ],
                                    State::Missing if Vault::can_be_found(item) => &[
                                        (8, "Look for it"),
                                        (9, "Take off the list…"),
                                        (5, "Show details"),
                                    ],
                                    State::Missing => {
                                        &[(9, "Take off the list…"), (5, "Show details")]
                                    }
                                };
                                for (code, label) in entries {
                                    if ui.button(*label).clicked() {
                                        menu_action = Some((*code, item.id.clone()));
                                        ui.close_menu();
                                    }
                                }
                            });
                        }
                    });
                if let Some(id) = toggled {
                    if !self.checked.remove(&id) {
                        self.checked.insert(id.clone());
                    }
                    self.anchor = Some(id);
                }
                if let Some(id) = clicked {
                    let modifiers = ui.input(|i| i.modifiers);
                    self.row_clicked(id, modifiers, &visible);
                }
            });
        if let Some(id) = quick {
            self.quick_action(&ctx, sh, &id);
        }
        if let Some((code, id)) = menu_action {
            match code {
                0 => self.start(&ctx, sh, Op::OpenTemp(vec![id])),
                1 => self.start(&ctx, sh, Op::Relock(vec![id])),
                2 => self.ask_release(&ctx, sh, vec![id]),
                3 => self.start(&ctx, sh, Op::Repair(vec![id])),
                4 => self.ask_group(vec![id]),
                6 => {
                    // On a ticked row: every ticked item. Otherwise this one.
                    let ids = if self.checked.contains(&id) {
                        self.acting_on()
                    } else {
                        vec![id]
                    };
                    self.ask_change_mode(sh, ids);
                }
                7 => self.reveal_item(&ctx, sh, &id),
                8 => self.find_missing(&ctx, sh, &id),
                9 => self.ask_forget(&id),
                _ => {
                    self.selected = Some(id);
                    self.group_edit = None;
                }
            }
        }

        // ---- Batch bar --------------------------------------------------------------
        if batch_bar {
            ui.add_space(6.0);
            self.batch_bar(ui, sh, &visible);
        }
    }

    /// "Select": all shown, by protection, by group, the open ones, none.
    fn select_menu(&mut self, ui: &mut Ui) {
        let modes: Vec<Mode> = Mode::ALL
            .into_iter()
            .filter(|m| self.snap.items.iter().any(|i| i.mode == *m))
            .collect();
        let groups = self.snap.groups.clone();
        ui.menu_button(Icon::DONE.with("Select"), |ui| {
            ui.set_min_width(220.0);
            if ui.button("Everything shown\tCtrl+A").clicked() {
                self.select_all_shown();
                ui.close_menu();
            }
            ui.menu_button("By protection", |ui| {
                for m in &modes {
                    let n = self.snap.items.iter().filter(|i| i.mode == *m).count();
                    if ui.button(format!("{} ({n})", m.title())).clicked() {
                        let m = *m;
                        self.select_where(|i| i.mode == m);
                        ui.close_menu();
                    }
                }
            });
            if !groups.is_empty() {
                ui.menu_button("By group", |ui| {
                    for g in &groups {
                        let n = self.snap.items.iter().filter(|i| &i.group == g).count();
                        if ui.button(format!("{g} ({n})")).clicked() {
                            self.select_where(|i| &i.group == g);
                            ui.close_menu();
                        }
                    }
                });
            }
            if ui.button("Open for now").clicked() {
                let open: Vec<String> = self
                    .snap
                    .items
                    .iter()
                    .filter(|i| self.state_of(&i.id) == State::Open)
                    .map(|i| i.id.clone())
                    .collect();
                self.checked = open.into_iter().collect();
                ui.close_menu();
            }
            ui.separator();
            if ui.button("None\tEsc").clicked() {
                self.checked.clear();
                ui.close_menu();
            }
            ui.label(
                RichText::new("Ctrl+click adds a row, Shift+click a range.")
                    .size(12.0)
                    .color(pal(ui).faint),
            );
        })
        .response
        .on_hover_text("Select several items: all shown, by protection or by group");
    }

    fn batch_bar(&mut self, ui: &mut Ui, sh: &mut Shared, visible: &[Item]) {
        let p = pal(ui);
        let ctx = ui.ctx().clone();
        let chosen: Vec<&Item> = self
            .snap
            .items
            .iter()
            .filter(|i| self.checked.contains(&i.id))
            .collect();
        let size: u64 = chosen.iter().map(|i| i.size).sum();
        let ids: Vec<String> = chosen.iter().map(|i| i.id.clone()).collect();
        let hidden = chosen
            .iter()
            .filter(|i| !visible.iter().any(|v| v.id == i.id))
            .count();
        let locked: Vec<String> = chosen
            .iter()
            .filter(|i| self.state_of(&i.id) == State::Locked)
            .map(|i| i.id.clone())
            .collect();
        let open: Vec<String> = chosen
            .iter()
            .filter(|i| self.state_of(&i.id) == State::Open)
            .map(|i| i.id.clone())
            .collect();
        let narrow = ui.available_width() < 820.0;
        let mut action = 0u8;
        Frame::new()
            .fill(p.card)
            .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.5)))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(16, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if narrow {
                            format!("{} selected", ids.len())
                        } else {
                            format!("{} selected", count_text(ids.len()))
                        })
                        .font(semibold(14.5)),
                    );
                    if !narrow {
                        let mut text = format!("· {}", human_size(size));
                        if hidden > 0 {
                            text.push_str(&format!(" · {hidden} not shown by this filter"));
                        }
                        ui.label(RichText::new(text).color(p.muted));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::ghost_button(ui, "Clear").clicked() {
                            action = 5;
                        }
                        if widgets::ghost_button(ui, "Unlock permanently").clicked() {
                            action = 3;
                        }
                        if widgets::ghost_button(ui, "Set group").clicked() {
                            action = 4;
                        }
                        if widgets::ghost_button(ui, "Change mode…")
                            .on_hover_text("Protect the selected items another way (Ctrl+M)")
                            .clicked()
                        {
                            action = 6;
                        }
                        if widgets::ghost_button_enabled(ui, "Lock again", !open.is_empty())
                            .on_disabled_hover_text("None of the selected items is open")
                            .clicked()
                        {
                            action = 2;
                        }
                        if widgets::primary_button(ui, "Unlock temporarily", !locked.is_empty())
                            .on_disabled_hover_text("None of the selected items is locked")
                            .clicked()
                        {
                            action = 1;
                        }
                    });
                });
            });
        match action {
            1 => self.start(&ctx, sh, Op::OpenTemp(locked)),
            2 => self.start(&ctx, sh, Op::Relock(open)),
            3 => self.ask_release(&ctx, sh, ids),
            4 => self.ask_group(ids),
            5 => self.checked.clear(),
            6 => {
                let ids = self.acting_on();
                self.ask_change_mode(sh, ids);
            }
            _ => {}
        }
    }

    /// Shown while nothing is protected yet: what the three modes do.
    fn first_items_state(&mut self, ui: &mut Ui, sh: &mut Shared) {
        let p = pal(ui);
        let ctx = ui.ctx().clone();
        let (mut add_files, mut add_folder) = (false, false);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() * 0.08).clamp(10.0, 70.0));
                    let (rect, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                    ui.painter()
                        .circle_filled(rect.center(), 36.0, p.accent.gamma_multiply(0.14));
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        Icon::LOCK.glyph(),
                        regular(30.0),
                        p.accent,
                    );
                    ui.add_space(10.0);
                    ui.label(RichText::new("Nothing is protected yet").font(semibold(20.0)));
                    ui.label(
                        RichText::new(
                            "Drop files or folders anywhere on this window, or choose them here.",
                        )
                        .color(p.muted),
                    );
                    ui.add_space(8.0);
                    // A fixed-size row so the two buttons sit in the middle.
                    ui.allocate_ui_with_layout(
                        vec2(280.0, 36.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            if widgets::primary_button(ui, &Icon::ADD.with("Add files"), true)
                                .clicked()
                            {
                                add_files = true;
                            }
                            if widgets::primary_button(
                                ui,
                                &Icon::NEW_FOLDER.with("Add folder"),
                                true,
                            )
                            .clicked()
                            {
                                add_folder = true;
                            }
                        },
                    );
                    ui.add_space(22.0);
                });
                let total = ui.available_width().min(900.0);
                let pad = ((ui.available_width() - total) / 2.0).max(0.0);
                let card_w = (total - 32.0) / 3.0;
                ui.horizontal_top(|ui| {
                    ui.add_space(pad);
                    ui.spacing_mut().item_spacing.x = 16.0;
                    for (icon, color, title, text) in [
                        (
                            Icon::LOCK,
                            p.muted,
                            "Lock",
                            "The item stays where it is. Anyone who tries to open, copy or delete it gets \"access denied\".",
                        ),
                        (
                            Icon::HIDE,
                            p.accent,
                            "Hide",
                            "The item leaves its folder and is kept elsewhere on the same drive under a random name, so search tools cannot find it by name.",
                        ),
                        (
                            Icon::KEY,
                            p.info,
                            "Ask for password on open",
                            "A stand-in with the same name stays in place. Double-click it, type the password, and the item opens. It locks again on its own.",
                        ),
                    ] {
                        Frame::new()
                            .fill(p.card)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::same(18))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 36.0);
                                ui.set_min_height(150.0);
                                ui.vertical(|ui| {
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                                    ui.painter().circle_filled(
                                        rect.center(),
                                        20.0,
                                        color.gamma_multiply(0.15),
                                    );
                                    ui.painter().text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        icon.glyph(),
                                        regular(18.0),
                                        color,
                                    );
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(title).font(semibold(16.0)));
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(text).size(13.5).color(p.muted),
                                        )
                                        .wrap(),
                                    );
                                });
                            });
                    }
                });
            });
        if add_files || add_folder {
            self.pick_and_offer(&ctx, sh, add_folder);
        }
    }

    fn table_header(&mut self, ui: &mut Ui, cols: &Columns, visible: &[Item]) {
        let p = pal(ui);
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
        ui.painter().hline(
            rect.x_range().shrink(6.0),
            rect.bottom() - 1.0,
            Stroke::new(1.0_f32, p.border),
        );
        let all_checked =
            !visible.is_empty() && visible.iter().all(|x| self.checked.contains(&x.id));
        let any_checked = visible.iter().any(|x| self.checked.contains(&x.id));
        let cb = Rect::from_min_size(rect.min, vec2(40.0, rect.height()));
        let cb_resp = ui
            .interact(cb, ui.id().with("cb-all"), Sense::click())
            .on_hover_text("Select all shown items");
        let state = if all_checked {
            Some(true)
        } else if any_checked {
            None
        } else {
            Some(false)
        };
        widgets::paint_checkbox(ui, cb, state, cb_resp.hovered());
        if cb_resp.clicked() {
            if all_checked {
                for x in visible {
                    self.checked.remove(&x.id);
                }
            } else {
                for x in visible {
                    self.checked.insert(x.id.clone());
                }
            }
        }

        let mut x = rect.left() + LEFT;
        let mut sort = self.sort;
        let mut header =
            |ui: &mut Ui, x: &mut f32, label: &str, col: SortCol, w: f32, right: bool| {
                if w <= 0.0 {
                    return;
                }
                let r =
                    Rect::from_min_max(pos2(*x, rect.top()), pos2(*x + w - 12.0, rect.bottom()));
                let resp = ui
                    .interact(r, ui.id().with(("hdr", label)), Sense::click())
                    .on_hover_text(format!("Sort by {}", label.to_lowercase()));
                let active = sort.0 == col;
                let color = if active {
                    p.text
                } else if resp.hovered() {
                    p.muted
                } else {
                    p.faint
                };
                let arrow = if !active {
                    ""
                } else if sort.1 {
                    Icon::SORT_UP.glyph()
                } else {
                    Icon::SORT_DOWN.glyph()
                };
                let text = if right {
                    format!("{arrow} {label}")
                } else {
                    format!("{label} {arrow}")
                };
                if right {
                    widgets::text_in_right(ui, r, text.trim(), semibold(12.0), color);
                } else {
                    widgets::text_in(ui, r, text.trim(), semibold(12.0), color);
                }
                if resp.clicked() {
                    sort = if active {
                        (col, !sort.1)
                    } else {
                        (col, !matches!(col, SortCol::Size | SortCol::Date))
                    };
                }
                *x += w;
            };
        header(ui, &mut x, "NAME", SortCol::Name, cols.name, false);
        header(
            ui,
            &mut x,
            "LOCATION",
            SortCol::Location,
            cols.location,
            false,
        );
        header(ui, &mut x, "PROTECTION", SortCol::Mode, cols.mode, false);
        header(ui, &mut x, "STATE", SortCol::State, cols.state, false);
        header(ui, &mut x, "SIZE", SortCol::Size, cols.size, true);
        if cols.size > 0.0 {
            x += 12.0;
        }
        header(
            ui,
            &mut x,
            "PROTECTED",
            SortCol::Date,
            cols.date - 12.0,
            false,
        );
        self.sort = sort;
    }

    // ----------------------------------------------------------------------------------
    // Details panel
    // ----------------------------------------------------------------------------------

    pub(super) fn details_ui(&mut self, ui: &mut Ui, sh: &mut Shared) {
        let p = pal(ui);
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        ui.painter().vline(
            full.left() - 18.0,
            full.y_range().expand(18.0),
            Stroke::new(1.0_f32, p.border),
        );
        let Some(item) = self
            .selected
            .as_deref()
            .and_then(|id| self.snap.item(id))
            .cloned()
        else {
            self.selected = None;
            return;
        };
        let state = self.state_of(&item.id);
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Details").font(semibold(13.0)).color(p.faint));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, Icon::CLOSE, "Close (Esc)").clicked() {
                    close = true;
                }
            });
        });
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
            widgets::kind_tile(ui, rect, &item.name, item.kind == Kind::Folder);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                widgets::text(ui, &item.name, 17.0, true, p.text);
                ui.label(RichText::new(kind_text(&item)).color(p.muted));
            });
        });
        ui.horizontal_wrapped(|ui| {
            widgets::badge(ui, item.mode.label(), mode_color(&p, item.mode));
            widgets::badge(ui, state.label(), state_color(&p, state));
            if item.reduced {
                widgets::badge(ui, "Reduced protection", p.warn);
            }
        });
        ui.add_space(4.0);

        let mut action = 0u8;
        ui.horizontal_wrapped(|ui| {
            match state {
                State::Locked => {
                    if widgets::primary_button(ui, &Icon::UNLOCK.with("Unlock temporarily"), true)
                        .on_hover_text(
                            "Put it back for now. It can be locked again with one click.",
                        )
                        .clicked()
                    {
                        action = 1;
                    }
                }
                State::Open => {
                    if widgets::primary_button(ui, &Icon::LOCK.with("Lock again"), true).clicked() {
                        action = 2;
                    }
                }
                State::Missing => {
                    if Vault::can_be_found(&item)
                        && widgets::primary_button(ui, &Icon::SEARCH.with("Look for it"), true)
                            .on_hover_text("It was renamed or moved: search its drive for it")
                            .clicked()
                    {
                        action = 7;
                    }
                    if widgets::ghost_button(ui, "Take off the list…")
                        .on_hover_text("It is gone for good: forget it")
                        .clicked()
                    {
                        action = 8;
                    }
                }
                State::Tampered => {
                    if widgets::primary_button(ui, &Icon::REPAIR.with("Repair"), true)
                        .on_hover_text("Put the recorded protection back")
                        .clicked()
                    {
                        action = 3;
                    }
                }
            }
            if state != State::Missing {
                let reachable = super::reveal::accessible(&item, state);
                if widgets::ghost_button(ui, &Icon::FOLDER_OPEN.with("Open in File Explorer"))
                    .on_hover_text(if reachable {
                        "Open it in File Explorer (Ctrl+E)"
                    } else {
                        "It is locked: VeilForge offers to unlock it for now first (Ctrl+E)"
                    })
                    .clicked()
                {
                    action = 5;
                }
                if widgets::ghost_button(ui, "Change mode…")
                    .on_hover_text("Protect it another way, without taking it off the list (Ctrl+M)")
                    .clicked()
                {
                    action = 6;
                }
            }
            if state != State::Missing
                && widgets::ghost_button(ui, "Unlock permanently")
                    .on_hover_text("Stop protecting it and restore everything exactly as it was")
                .clicked()
            {
                action = 4;
            }
        });
        ui.add_space(6.0);
        widgets::divider(ui);

        let mut save_group: Option<String> = None;
        let mut show_location = false;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                match state {
                    State::Tampered => widgets::banner(
                        ui,
                        Icon::WARNING,
                        p.danger,
                        "Its protection was changed from outside VeilForge. \"Repair\" puts it back.",
                    ),
                    State::Missing => widgets::banner(
                        ui,
                        Icon::WARNING,
                        p.danger,
                        if !Vault::can_be_found(&item) {
                            "The item is not in the holding folder any more. If its drive is not connected, connect it. If it is gone for good, take it off the list."
                        } else {
                            "The item is not where VeilForge left it. If it was renamed or moved on the same drive, VeilForge can look for it. If it is in the Recycle Bin, restore it. If it is gone for good, take it off the list."
                        },
                    ),
                    _ => {}
                }
                widgets::field(ui, "Original location", &item.original);
                widgets::field(ui, "Protection", mode_sentence(&item));
                let state_text = match (state, item.open_since) {
                    (State::Open, Some(since)) => {
                        format!("Temporarily open since {}", fmt_datetime(since))
                    }
                    _ => state.label().to_string(),
                };
                widgets::field(ui, "State", &state_text);
                if state == State::Open {
                    widgets::field(
                        ui,
                        "Locks again",
                        &relock_sentence(
                            sh.settings.relock_idle_minutes,
                            sh.settings.relock_on_session_lock,
                        ),
                    );
                }
                let size = match item.kind {
                    Kind::File => human_size(item.size),
                    Kind::Folder => format!(
                        "{} in {} file{}",
                        human_size(item.size),
                        thousands(item.files),
                        if item.files == 1 { "" } else { "s" }
                    ),
                };
                widgets::field(ui, "Size when protected", &size);
                widgets::field(ui, "Protected on", &fmt_datetime(item.locked_at));

                // Group: a text box that saves on Enter or with the button.
                ui.label(RichText::new("Group").size(12.0).color(p.faint));
                ui.add_space(-4.0);
                let editing = matches!(&self.group_edit, Some((id, _)) if *id == item.id);
                if !editing {
                    self.group_edit = Some((item.id.clone(), item.group.clone()));
                }
                if let Some((_, text)) = &mut self.group_edit {
                    let changed = text.trim() != item.group;
                    widgets::left_row(ui, 34.0, |ui| {
                        let w = ui.available_width() - if changed { 76.0 } else { 0.0 };
                        let resp = widgets::text_input(ui, text, "No group", w);
                        let enter =
                            resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if changed && (widgets::ghost_button(ui, "Save").clicked() || enter) {
                            save_group = Some(text.trim().to_string());
                        }
                    });
                }
                ui.add_space(2.0);

                let drive = if item.reduced {
                    format!("{} (no permissions on this drive)", item.volume)
                } else {
                    item.volume.clone()
                };
                widgets::field(ui, "Drive", &drive);
                if let Some(hold) = &item.hold_path {
                    widgets::field(
                        ui,
                        if state == State::Open {
                            "Holding folder place (used again when locked)"
                        } else {
                            "Kept in the holding folder as"
                        },
                        hold,
                    );
                }
                if let Some(standin) = &item.standin {
                    widgets::field(ui, "Stand-in shortcut", standin);
                }
                if item.kind == Kind::Folder && item.hides() {
                    let text = if item.scrambled {
                        format!(
                            "Scrambled: {} name{} inside were replaced with random ones",
                            thousands(item.children.len() as u64),
                            if item.children.len() == 1 { "" } else { "s" }
                        )
                    } else {
                        "Not scrambled: names inside are unchanged".to_string()
                    };
                    widgets::field(ui, "Names inside", &text);
                }
                if item.reduced {
                    widgets::banner(
                        ui,
                        Icon::INFO,
                        p.warn,
                        "This drive has no permissions (FAT or exFAT), so the item is only hidden. Anyone who finds the holding folder can open it.",
                    );
                }
                ui.add_space(4.0);
                if widgets::ghost_button(ui, &Icon::FOLDER_OPEN.with("Show original location"))
                    .clicked()
                {
                    show_location = true;
                }
            });

        if close {
            self.selected = None;
            self.group_edit = None;
        }
        if let Some(group) = save_group {
            self.group_edit = None;
            self.start(&ctx, sh, Op::SetGroup(vec![item.id.clone()], group));
        }
        if show_location {
            if sh.demo {
                sh.toast("Demo: File Explorer is not opened.", false);
            } else if let Err(e) =
                crate::sys::reveal_in_explorer(std::path::Path::new(&item.original))
            {
                sh.toast(e, true);
            }
        }
        match action {
            1 => self.start(&ctx, sh, Op::OpenTemp(vec![item.id])),
            2 => self.start(&ctx, sh, Op::Relock(vec![item.id])),
            3 => self.start(&ctx, sh, Op::Repair(vec![item.id])),
            4 => self.ask_release(&ctx, sh, vec![item.id]),
            5 => self.reveal_item(&ctx, sh, &item.id),
            6 => self.ask_change_mode(sh, vec![item.id]),
            7 => self.find_missing(&ctx, sh, &item.id),
            8 => self.ask_forget(&item.id),
            _ => {}
        }
    }
}

/// The standard page header: title, subtitle and right-aligned actions.
pub(super) fn page_header(ui: &mut Ui, title: &str, subtitle: &str, actions: impl FnOnce(&mut Ui)) {
    let p = pal(ui);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(title).font(semibold(24.0)));
            ui.label(RichText::new(subtitle).color(p.muted));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), actions);
    });
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_fit_every_width() {
        for width in [520.0_f32, 672.0, 800.0, 1012.0, 1400.0, 2400.0] {
            let c = Columns::for_width(width);
            let used = LEFT + RIGHT + c.name + c.location + c.mode + c.state + c.size + c.date;
            assert!(used <= width + 0.5, "{width}: {used}");
            assert!(c.name >= 120.0);
        }
        let wide = Columns::for_width(1012.0);
        assert!(wide.location > 0.0 && wide.date > 0.0);
        let narrow = Columns::for_width(672.0);
        assert_eq!(narrow.location, 0.0);
    }

    #[test]
    fn relock_sentences_follow_the_settings() {
        assert_eq!(
            relock_sentence(15, true),
            "On its own after 15 minutes without keyboard or mouse activity, when Windows locks, sleeps or you sign out, and when you exit VeilForge. Or with \"Lock again\"."
        );
        assert!(relock_sentence(60, false).starts_with("On its own after 1 hour without"));
        assert!(relock_sentence(0, true).starts_with("On its own when Windows locks"));
        assert!(relock_sentence(0, false).starts_with("Only when you choose"));
    }

    // ----------------------------------------------------------------------------------
    // The main window's buttons, without a window: the same functions the
    // clicks call, on generated files in a sandbox in the temp folder.
    // ----------------------------------------------------------------------------------

    use super::super::app::Msg;
    use super::super::ops::{OpKind, Snapshot};
    use crate::engine::cleanup::SandboxGuard;
    use crate::engine::Env;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::Receiver;
    use std::time::Duration;

    const PW: &str = "a long master password";

    /// Delivers worker results to the window state until `done` says so.
    fn pump(
        main: &mut Main,
        sh: &mut Shared,
        ctx: &egui::Context,
        rx: &Receiver<Msg>,
        done: impl Fn(&Main) -> bool,
    ) {
        while !done(main) {
            let msg = rx
                .recv_timeout(Duration::from_secs(60))
                .expect("the worker answers");
            main.message(ctx, sh, msg);
        }
    }

    fn idle(main: &Main) -> bool {
        main.job.is_none()
    }

    fn id_of(main: &Main, name: &str) -> String {
        main.snap
            .items
            .iter()
            .find(|i| i.name == name)
            .unwrap_or_else(|| panic!("{name} is in the list"))
            .id
            .clone()
    }

    fn confirm(main: &mut Main, sh: &mut Shared, ctx: &egui::Context) {
        match main.dialog.take() {
            Some(Dialog::Confirm { action, .. }) => {
                let op = match action {
                    ConfirmAction::Release(ids) => Op::Release(ids),
                    ConfirmAction::OpenTemp(ids) => Op::OpenTemp(ids),
                    ConfirmAction::Forget(id) => Op::Forget(vec![id]),
                    ConfirmAction::OpenTempAndReveal(id) => {
                        main.pending_reveal = Some(id.clone());
                        Op::OpenTemp(vec![id])
                    }
                };
                main.start(ctx, sh, op);
            }
            _ => panic!("a confirmation was expected"),
        }
    }

    #[test]
    fn the_main_windows_buttons_protect_unlock_lock_and_restore() {
        let sandbox = SandboxGuard::new("buttons");
        let env = Env::sandbox(sandbox.path());
        let work = sandbox.path().join("work");
        let folder = work.join("Family papers");
        std::fs::create_dir_all(folder.join("inner")).unwrap();
        std::fs::write(folder.join("inner").join("scan.jpg"), [1u8, 2, 3]).unwrap();
        std::fs::write(folder.join("list.txt"), b"list").unwrap();
        let letter = work.join("Letter.txt");
        std::fs::write(&letter, b"letter").unwrap();
        // "Documents" in Kurdish: right-to-left names go through every step too.
        let kurdish = work.join("بەڵگەنامەکان ڕاپۆرت.txt");
        std::fs::write(&kurdish, "ناوەڕۆک".as_bytes()).unwrap();
        let check = |folder: &Path, letter: &Path, kurdish: &Path| {
            assert_eq!(std::fs::read(folder.join("list.txt")).unwrap(), b"list");
            assert_eq!(
                std::fs::read(folder.join("inner").join("scan.jpg")).unwrap(),
                [1u8, 2, 3]
            );
            assert_eq!(std::fs::read(letter).unwrap(), b"letter");
            assert_eq!(std::fs::read(kurdish).unwrap(), "ناوەڕۆک".as_bytes());
        };

        let (mut sh, rx) = Shared::for_test(env.clone());
        let ctx = egui::Context::default();
        let vault = Vault::create(env.clone(), PW).unwrap();
        let mut main = Main::new(Snapshot::of(&vault), None);
        *sh.core.lock_vault() = Some(vault);
        sh.core
            .ui_locked
            .store(false, std::sync::atomic::Ordering::SeqCst);

        // "Add files" / a drop: the dialog opens and the engine looks at each path.
        main.offer_protect(&ctx, &mut sh, vec![folder.clone(), letter.clone()]);
        // A second drop while the dialog is open joins the list; a path that
        // is already in it is not added twice.
        let added = main.add_to_protect(
            &ctx,
            &sh,
            vec![
                kurdish.clone(),
                PathBuf::from(letter.to_string_lossy().to_uppercase()),
            ],
        );
        assert_eq!(added, 1);
        let checked = |main: &Main| match &main.dialog {
            Some(Dialog::Protect(dlg)) => dlg.rows.iter().all(|r| r.pre.is_some()),
            _ => true,
        };
        pump(&mut main, &mut sh, &ctx, &rx, checked);
        let plan = match main.dialog.take() {
            Some(Dialog::Protect(dlg)) => {
                assert_eq!(dlg.rows.len(), 3);
                dlg.plan()
            }
            _ => panic!("the protect dialog is open"),
        };
        assert_eq!(plan.len(), 3, "nothing in the sandbox is refused");

        // "Protect": everything is hidden (the usual way) and listed.
        main.start(&ctx, &mut sh, Op::Protect(plan, None));
        assert!(main.busy());
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert!(main.dialog.is_none(), "no problems to report");
        assert_eq!(main.snap.items.len(), 3);
        assert!(main
            .snap
            .items
            .iter()
            .all(|i| main.state_of(&i.id) == State::Locked));
        assert!(!folder.exists() && !letter.exists() && !kurdish.exists());
        assert_eq!(main.open_count(), 0);
        let (folder_id, letter_id, kurdish_id) = (
            id_of(&main, "Family papers"),
            id_of(&main, "Letter.txt"),
            id_of(&main, "بەڵگەنامەکان ڕاپۆرت.txt"),
        );
        // Search finds the Kurdish name by a part of it.
        main.search = "ڕاپۆرت".to_string();
        assert_eq!(main.visible_items().len(), 1);
        main.search.clear();

        // The quick action of a locked row: unlock temporarily.
        main.quick_action(&ctx, &mut sh, &kurdish_id);
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_eq!(main.state_of(&kurdish_id), State::Open);
        assert_eq!(std::fs::read(&kurdish).unwrap(), "ناوەڕۆک".as_bytes());
        assert_eq!(main.open_count(), 1);
        // The same button on an open row: lock again.
        main.quick_action(&ctx, &mut sh, &kurdish_id);
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_eq!(main.state_of(&kurdish_id), State::Locked);
        assert!(!kurdish.exists());

        // "Unlock all" asks first, then everything is back for now.
        main.ask_unlock_all();
        confirm(&mut main, &mut sh, &ctx);
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_eq!(main.open_count(), 3);
        check(&folder, &letter, &kurdish);
        // "Lock all".
        main.start(&ctx, &mut sh, Op::RelockAll);
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_eq!(main.open_count(), 0);
        assert!(!folder.exists() && !letter.exists() && !kurdish.exists());

        // "Unlock permanently" asks first (the default), then forgets the item.
        main.ask_release(&ctx, &mut sh, vec![letter_id.clone()]);
        confirm(&mut main, &mut sh, &ctx);
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_eq!(std::fs::read(&letter).unwrap(), b"letter");
        assert!(main.snap.item(&letter_id).is_none());
        assert_eq!(main.snap.items.len(), 2);

        // Setting a group from the details panel.
        main.start(
            &ctx,
            &mut sh,
            Op::SetGroup(vec![folder_id.clone()], "خێزان".into()),
        );
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_eq!(main.snap.groups, vec!["خێزان".to_string()]);

        // Panic restore with a wrong password: refused, counted and logged.
        main.start(
            &ctx,
            &mut sh,
            Op::PanicRestore(zeroize::Zeroizing::new("not the password".to_string())),
        );
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert!(matches!(main.dialog, Some(Dialog::Panic(_))));
        assert_eq!(main.attempts.failures(), 1);
        assert_eq!(main.snap.items.len(), 2, "nothing was restored");
        let log = crate::attempts::Log::load(&env.data_dir);
        assert_eq!(log.entries.len(), 1);
        assert_eq!(log.entries[0].place, crate::attempts::Place::Restore);
        main.dialog = None;

        // With the right one: everything is back exactly, nothing is listed.
        main.start(
            &ctx,
            &mut sh,
            Op::PanicRestore(zeroize::Zeroizing::new(PW.to_string())),
        );
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert!(matches!(main.dialog, Some(Dialog::Results(_))));
        assert!(main.snap.items.is_empty());
        check(&folder, &letter, &kurdish);
        let _ = (folder_id, kurdish_id);

        // Nothing is left behind in the holding folder.
        drop(sh);
        let hold = sandbox.path().join("hold");
        let left: Vec<_> = walk(&hold);
        assert!(left.is_empty(), "left in the holding folder: {left:?}");
    }

    #[test]
    fn change_mode_from_the_window_and_explorer_only_on_request() {
        use crate::engine::change::OpenItems;
        let sandbox = SandboxGuard::new("buttons-change");
        let env = Env::sandbox(sandbox.path());
        let work = sandbox.path().join("work");
        std::fs::create_dir_all(work.join("Folder")).unwrap();
        std::fs::write(work.join("Folder").join("in.txt"), b"in").unwrap();
        for n in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(work.join(n), n.as_bytes()).unwrap();
        }
        let (mut sh, rx) = Shared::for_test(env.clone());
        let (launcher, launched) = super::super::reveal::Launcher::fake();
        sh.launcher = launcher;
        let ctx = egui::Context::default();
        let vault = Vault::create(env.clone(), PW).unwrap();
        let mut main = Main::new(Snapshot::of(&vault), None);
        *sh.core.lock_vault() = Some(vault);
        sh.core
            .ui_locked
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let plan: Vec<_> = ["a.txt", "b.txt", "c.txt", "Folder"]
            .iter()
            .map(|n| (work.join(n), crate::engine::ProtectOptions::default()))
            .collect();
        main.start(&ctx, &mut sh, Op::Protect(plan, None));
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_eq!(main.snap.items.len(), 4);
        let ids: Vec<String> = ["a.txt", "b.txt", "c.txt", "Folder"]
            .iter()
            .map(|n| id_of(&main, n))
            .collect();

        // Selecting: a plain click shows details, Ctrl+click ticks, Shift+click a range.
        main.sort = (super::SortCol::Name, true);
        let visible = main.visible_items();
        let order: Vec<String> = visible.iter().map(|i| i.name.clone()).collect();
        assert_eq!(order, vec!["a.txt", "b.txt", "c.txt", "Folder"]);
        main.row_clicked(ids[0].clone(), egui::Modifiers::NONE, &visible);
        assert_eq!(main.selected.as_deref(), Some(ids[0].as_str()));
        main.row_clicked(ids[1].clone(), egui::Modifiers::COMMAND, &visible);
        assert_eq!(main.checked.len(), 2, "the shown one joins");
        main.row_clicked(ids[3].clone(), egui::Modifiers::SHIFT, &visible);
        assert_eq!(main.checked.len(), 3, "b to Folder");
        assert!(!main.checked.contains(&ids[0]));
        main.select_all_shown();
        assert_eq!(main.checked.len(), 4);
        main.select_where(|i| i.kind == crate::model::Kind::Folder);
        assert_eq!(main.checked.len(), 1);
        // Ctrl+A under a search ticks exactly what is shown: the folder
        // ticked before, now hidden by the search, is unticked.
        main.search = "b.txt".into();
        main.select_all_shown();
        assert_eq!(main.checked, [ids[1].clone()].into_iter().collect());
        main.search.clear();

        // "Change mode…" on a, b and c: to Read only.
        main.checked = ids[..3].iter().cloned().collect();
        let picked = main.acting_on();
        assert_eq!(picked, ids[..3].to_vec());
        main.ask_change_mode(&mut sh, picked);
        let op = match main.dialog.take() {
            Some(Dialog::ChangeMode(mut dlg)) => {
                dlg.mode = Mode::ReadOnly;
                assert_eq!(dlg.count(&main.snap), 3);
                assert!(dlg.summary(&main.snap).starts_with("3 items: 3 Hide and lock → Read only"));
                dlg.op()
            }
            _ => panic!("the change dialog is open"),
        };
        main.start(&ctx, &mut sh, op);
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert!(matches!(main.dialog, Some(Dialog::Results(_))), "a report");
        main.dialog = None;
        for id in &ids[..3] {
            let it = main.snap.item(id).expect("same id");
            assert_eq!(it.mode, Mode::ReadOnly);
            assert_eq!(main.state_of(id), State::Locked);
        }
        assert_eq!(std::fs::read(work.join("a.txt")).unwrap(), b"a.txt");

        // "Stop": nothing after the flag is changed.
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        main.start(
            &ctx,
            &mut sh,
            Op::ChangeMode {
                ids: ids[..3].to_vec(),
                change: crate::engine::change::ModeChange::to(Mode::Lock),
                open: OpenItems::Skip,
                cancel,
            },
        );
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert!(ids[..3]
            .iter()
            .all(|id| main.snap.item(id).unwrap().mode == Mode::ReadOnly));
        main.dialog = None;

        // Unlocking never opens File Explorer.
        main.start(&ctx, &mut sh, Op::OpenTemp(vec![ids[3].clone()]));
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_eq!(main.state_of(&ids[3]), State::Open);
        main.start(&ctx, &mut sh, Op::Relock(vec![ids[3].clone()]));
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert!(launched.lock().unwrap().is_empty(), "nothing opened by unlocking");

        // "Open in File Explorer" on a read-only file: opened at once, selected.
        main.reveal_item(&ctx, &mut sh, &ids[0]);
        assert!(main.dialog.is_none());
        assert_eq!(
            launched.lock().unwrap().as_slice(),
            &[(work.join("a.txt"), false)]
        );
        // On a hidden folder: asks to unlock for now first, then opens the folder.
        main.reveal_item(&ctx, &mut sh, &ids[3]);
        assert!(matches!(
            main.dialog,
            Some(Dialog::Confirm { action: ConfirmAction::OpenTempAndReveal(_), .. })
        ));
        assert_eq!(launched.lock().unwrap().len(), 1, "not before the unlock");
        confirm(&mut main, &mut sh, &ctx);
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_eq!(main.state_of(&ids[3]), State::Open);
        assert_eq!(
            launched.lock().unwrap().last().unwrap(),
            &(work.join("Folder"), true)
        );
        assert!(main.pending_reveal.is_none());

        main.start(&ctx, &mut sh, Op::PanicRestore(zeroize::Zeroizing::new(PW.to_string())));
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert!(main.snap.items.is_empty());
        assert_eq!(std::fs::read(work.join("Folder").join("in.txt")).unwrap(), b"in");
        assert_eq!(launched.lock().unwrap().len(), 2, "restoring opened nothing either");
    }

    /// Review of 1.3.0: "Open in File Explorer" that had to unlock first,
    /// and whose unlock failed (or never started because another job was
    /// running), must not stay behind and open File Explorer after a later,
    /// ordinary unlock.
    #[test]
    fn a_failed_unlock_for_explorer_never_opens_it_on_a_later_unlock() {
        let sandbox = SandboxGuard::new("buttons-reveal-stale");
        let env = Env::sandbox(sandbox.path());
        let work = sandbox.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        let file = work.join("a.txt");
        std::fs::write(&file, b"mine").unwrap();
        let (mut sh, rx) = Shared::for_test(env.clone());
        let (launcher, launched) = super::super::reveal::Launcher::fake();
        sh.launcher = launcher;
        let ctx = egui::Context::default();
        let vault = Vault::create(env.clone(), PW).unwrap();
        let mut main = Main::new(Snapshot::of(&vault), None);
        *sh.core.lock_vault() = Some(vault);
        sh.core
            .ui_locked
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let plan = vec![(file.clone(), crate::engine::ProtectOptions::mode(Mode::Hide))];
        main.start(&ctx, &mut sh, Op::Protect(plan, None));
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        let id = id_of(&main, "a.txt");
        assert!(!file.exists());

        // 1. The unlock "Open in File Explorer" asks for fails: another
        //    program has saved a file under the same name meanwhile.
        main.reveal_item(&ctx, &mut sh, &id);
        std::fs::write(&file, b"somebody else's").unwrap();
        confirm(&mut main, &mut sh, &ctx);
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_ne!(main.state_of(&id), State::Open);
        assert_eq!(std::fs::read(&file).unwrap(), b"somebody else's");
        main.dialog = None;
        std::fs::remove_file(&file).unwrap();

        // 2. The confirmation comes while another job is still running.
        main.reveal_item(&ctx, &mut sh, &id);
        main.job = Some(super::super::main_view::Job {
            kind: OpKind::Health,
            progress: Default::default(),
            started: std::time::Instant::now(),
            cancel: None,
            reveal: None,
        });
        confirm(&mut main, &mut sh, &ctx);
        main.job = None;

        // A plain "Unlock temporarily" later opens nothing.
        main.start(&ctx, &mut sh, Op::OpenTemp(vec![id.clone()]));
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_eq!(main.state_of(&id), State::Open);
        assert!(
            launched.lock().unwrap().is_empty(),
            "File Explorer opened by an ordinary unlock"
        );
        assert!(main.pending_reveal.is_none());
        main.start(&ctx, &mut sh, Op::Relock(vec![id.clone()]));
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        main.start(&ctx, &mut sh, Op::Release(vec![id.clone()]));
        pump(&mut main, &mut sh, &ctx, &rx, idle);
        assert_eq!(std::fs::read(&file).unwrap(), b"mine");
    }

    /// Every file below `dir` (folders that cannot be listed count as a file).
    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir) else {
            if dir.exists() {
                out.push(dir.to_path_buf());
            }
            return out;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
        out
    }

    #[test]
    fn parent_folder_text() {
        assert_eq!(
            parent_of("C:\\Users\\alex\\Documents\\Tax 2025"),
            "C:\\Users\\alex\\Documents"
        );
        assert_eq!(parent_of("D:\\Prototype"), "D:\\");
        assert_eq!(parent_of("name"), "name");
        assert_eq!(count_text(1), "1 item");
        assert_eq!(count_text(4), "4 items");
    }
}
