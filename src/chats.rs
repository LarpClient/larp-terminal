//! Lista rozmów po lewej: własne katalogi („Gry”, „Aplikacje”…), a reszta pogrupowana po projektach.
//! Pod prawym przyciskiem: zmiana nazwy, przenoszenie do katalogu i usuwanie.

use crate::chat::{age, group_heading, item};
use crate::past::PastChat;
use crate::settings::Settings;
use crate::topbar::Icon;
use crate::{fx, name_of, store, theme, App};
use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};

/// Jedna rozmowa na liście: otwarta albo z historii.
struct Row {
    root: PathBuf,
    /// Numery, pod którymi rozmowa jest znana (czat i sesje narzędzi).
    ids: Vec<String>,
    title: String,
    side: String,
    open: Option<usize>,
    past: Option<PastChat>,
    busy: bool,
    selected: bool,
}

/// Okienko otwarte z menu rozmowy albo katalogu.
pub enum ChatDialog {
    Rename { ids: Vec<String>, text: String },
    /// Nowy katalog, od razu z rozmową, jeśli powstaje z jej menu.
    NewCatalog { ids: Vec<String>, text: String },
    RenameCatalog { old: String, text: String },
    Delete { ids: Vec<String>, title: String, open: Option<(PathBuf, usize)> },
}

enum Action {
    Open(PathBuf, usize),
    Resume(PathBuf, Box<PastChat>),
    Close(PathBuf, usize),
    Move(Vec<String>, Option<String>),
    Ask(ChatDialog),
    Fold(String),
    DropCatalog(String),
}

impl Settings {
    fn chat_name(&self, ids: &[String]) -> Option<&String> {
        ids.iter().find_map(|id| self.chat_names.get(id))
    }

    fn catalog_of(&self, ids: &[String]) -> Option<&String> {
        ids.iter().find_map(|id| self.chat_catalog.get(id)).filter(|c| self.catalogs.contains(c))
    }

    fn hidden(&self, ids: &[String]) -> bool {
        ids.iter().any(|id| self.hidden_chats.contains(id))
    }

    /// Zapisujemy pod wszystkimi numerami, żeby wznowienie rozmowy nie zgubiło nazwy ani katalogu.
    fn rename_chat(&mut self, ids: &[String], name: &str) {
        for id in ids {
            if name.is_empty() {
                self.chat_names.remove(id);
            } else {
                self.chat_names.insert(id.clone(), name.to_string());
            }
        }
    }

    fn move_chat(&mut self, ids: &[String], catalog: Option<&str>) {
        for id in ids {
            match catalog {
                Some(c) => self.chat_catalog.insert(id.clone(), c.to_string()),
                None => self.chat_catalog.remove(id),
            };
        }
    }

    fn rename_catalog(&mut self, old: &str, new: &str) {
        for c in &mut self.catalogs {
            if c == old {
                *c = new.to_string();
            }
        }
        for c in self.chat_catalog.values_mut() {
            if c == old {
                *c = new.to_string();
            }
        }
    }
}

fn draw(ui: &mut egui::Ui, row: &Row, catalogs: &[String], mine: Option<&String>, actions: &mut Vec<Action>) {
    let dot = row.busy.then_some((Icon::Spark, theme::CHANGED));
    let response = item(ui, dot, &row.title, &row.side, row.selected).on_hover_text(format!(
        "{}\nProjekt: {}\nPrawy przycisk: nazwa, katalog, usuwanie",
        row.title,
        name_of(&row.root)
    ));
    response.context_menu(|ui| {
        ui.set_min_width(190.0);
        if ui.button("Zmień nazwę").clicked() {
            actions.push(Action::Ask(ChatDialog::Rename { ids: row.ids.clone(), text: row.title.clone() }));
            ui.close();
        }
        ui.menu_button("Przenieś do katalogu", |ui| {
            ui.set_min_width(170.0);
            for catalog in catalogs {
                if ui.selectable_label(mine == Some(catalog), catalog).clicked() {
                    actions.push(Action::Move(row.ids.clone(), Some(catalog.clone())));
                    ui.close();
                }
            }
            if mine.is_some() && ui.button("Wyjmij z katalogu").clicked() {
                actions.push(Action::Move(row.ids.clone(), None));
                ui.close();
            }
            if ui.button("+ Nowy katalog…").clicked() {
                actions.push(Action::Ask(ChatDialog::NewCatalog { ids: row.ids.clone(), text: String::new() }));
                ui.close();
            }
        });
        if let Some(i) = row.open
            && ui.button("Zamknij rozmowę").clicked()
        {
            actions.push(Action::Close(row.root.clone(), i));
            ui.close();
        }
        ui.separator();
        if ui.button(RichText::new("Usuń…").color(theme::REMOVED)).clicked() {
            actions.push(Action::Ask(ChatDialog::Delete {
                ids: row.ids.clone(),
                title: row.title.clone(),
                open: row.open.map(|i| (row.root.clone(), i)),
            }));
            ui.close();
        }
    });
    if response.clicked() {
        match (&row.open, &row.past) {
            (Some(i), _) => actions.push(Action::Open(row.root.clone(), *i)),
            (None, Some(chat)) => actions.push(Action::Resume(row.root.clone(), Box::new(chat.clone()))),
            _ => {}
        }
    } else if response.middle_clicked()
        && let Some(i) = row.open
    {
        actions.push(Action::Close(row.root.clone(), i));
    }
}

impl App {
    /// Wszystkie rozmowy z otwartych i ostatnio używanych projektów.
    fn rows(&mut self) -> Vec<Row> {
        let mut roots = self.tabs.clone();
        for root in &self.recent {
            if !roots.contains(root) {
                roots.push(root.clone());
            }
        }
        let past = self.past.for_projects(&roots);
        let mut rows = Vec::new();
        for (root, mut past) in roots.iter().zip(past) {
            let current = *root == self.project.root;
            let terminals = if current {
                Some(&mut self.terminals)
            } else {
                self.parked.iter_mut().find(|p| p.project.root == *root).map(|p| &mut p.terminals)
            };
            if let Some(list) = terminals {
                // otwartej rozmowy nie powtarzamy w historii
                past.retain(|c| !list.iter().any(|t| c.ids.iter().any(|id| t.holds(id))));
                for (i, t) in list.iter_mut().enumerate() {
                    let ids = t.ids();
                    let title = self
                        .settings
                        .chat_name(&ids)
                        .cloned()
                        .or_else(|| t.topic.clone())
                        .unwrap_or_else(|| t.title.clone());
                    let selected = current && !self.home && !self.overview && !self.show_plugins && i == self.active_term;
                    let (side, busy) = (String::new(), t.busy());
                    rows.push(Row { root: root.clone(), ids, title, side, open: Some(i), past: None, busy, selected });
                }
            }
            for chat in past {
                if self.settings.hidden(&chat.ids) {
                    continue;
                }
                let title = self.settings.chat_name(&chat.ids).cloned().unwrap_or_else(|| chat.title.clone());
                rows.push(Row {
                    root: root.clone(),
                    ids: chat.ids.clone(),
                    title,
                    side: age(&chat),
                    open: None,
                    past: Some(chat),
                    busy: false,
                    selected: false,
                });
            }
        }
        rows
    }

    pub fn chat_list(&mut self, ui: &mut egui::Ui, height: f32) {
        let rows = self.rows();
        let catalogs = self.settings.catalogs.clone();
        let collapsed = self.settings.collapsed.clone();
        let mut actions = Vec::new();
        egui::ScrollArea::vertical().id_salt("chats").max_height(height).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add_space(6.0);
            if item(ui, Some((Icon::Plus, theme::MUTED)), "Nowy katalog", "", false).clicked() {
                actions.push(Action::Ask(ChatDialog::NewCatalog { ids: Vec::new(), text: String::new() }));
            }
            for catalog in &catalogs {
                let key = format!("kat:{catalog}");
                let folded = collapsed.contains(&key);
                ui.add_space(10.0);
                let heading = group_heading(ui, catalog, folded).on_hover_text("Prawy przycisk: nazwa, usuwanie");
                if heading.clicked() {
                    actions.push(Action::Fold(key));
                }
                heading.context_menu(|ui| {
                    if ui.button("Zmień nazwę").clicked() {
                        let dialog = ChatDialog::RenameCatalog { old: catalog.clone(), text: catalog.clone() };
                        actions.push(Action::Ask(dialog));
                        ui.close();
                    }
                    if ui.button("Usuń katalog (czaty zostają)").clicked() {
                        actions.push(Action::DropCatalog(catalog.clone()));
                        ui.close();
                    }
                });
                if folded {
                    continue;
                }
                let mine: Vec<&Row> =
                    rows.iter().filter(|r| self.settings.catalog_of(&r.ids) == Some(catalog)).collect();
                if mine.is_empty() {
                    ui.label(RichText::new("   pusty (prawy przycisk na czacie)").size(11.5).color(theme::MUTED));
                }
                for row in mine {
                    draw(ui, row, &catalogs, Some(catalog), &mut actions);
                }
            }
            // reszta, pogrupowana po projektach
            let mut roots: Vec<&Path> = Vec::new();
            for row in rows.iter().filter(|r| self.settings.catalog_of(&r.ids).is_none()) {
                if !roots.contains(&row.root.as_path()) {
                    roots.push(&row.root);
                }
            }
            for root in roots {
                let key = root.to_string_lossy().into_owned();
                let folded = collapsed.contains(&key);
                ui.add_space(10.0);
                if group_heading(ui, &name_of(root), folded).on_hover_text(&key).clicked() {
                    actions.push(Action::Fold(key.clone()));
                }
                if folded {
                    continue;
                }
                let list: Vec<&Row> = rows
                    .iter()
                    .filter(|r| r.root == root && self.settings.catalog_of(&r.ids).is_none())
                    .collect();
                // długie grupy pokazują otwarte i kilka ostatnich
                let all = egui::Id::NULL.with(("wszystkie", &key));
                let limit = if ui.data(|d| d.get_temp(all).unwrap_or(false)) { list.len() } else { 6 };
                let hidden = list.len().saturating_sub(limit);
                for row in list.into_iter().take(limit) {
                    draw(ui, row, &catalogs, None, &mut actions);
                }
                if hidden > 0 && item(ui, None, &format!("Pokaż jeszcze {hidden}"), "", false).clicked() {
                    ui.data_mut(|d| d.insert_temp(all, true));
                }
            }
        });
        for action in actions {
            self.chat_action(ui.ctx(), action);
        }
    }

    fn close_chat(&mut self, root: &Path, i: usize) {
        if root == self.project.root {
            if i < self.terminals.len() {
                self.terminals.remove(i);
                if self.active_term > i {
                    self.active_term -= 1;
                }
            }
        } else if let Some(p) = self.parked.iter_mut().find(|p| p.project.root == root)
            && i < p.terminals.len()
        {
            p.terminals.remove(i);
            p.active_term = p.active_term.min(p.terminals.len().saturating_sub(1));
        }
    }

    fn chat_action(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Open(root, i) => {
                self.show_plugins = false;
                self.open_folder(ctx, root);
                self.active_term = i;
                self.home = false;
                if let Some(t) = self.terminals.get_mut(i) {
                    t.focus();
                }
            }
            Action::Resume(root, chat) => {
                self.show_plugins = false;
                // rozmowa należy do swojego projektu, więc najpierw na niego przechodzimy
                self.open_folder(ctx, root);
                self.resume(ctx, &chat);
            }
            Action::Close(root, i) => self.close_chat(&root, i),
            Action::Move(ids, catalog) => {
                self.settings.move_chat(&ids, catalog.as_deref());
                self.settings.save();
            }
            Action::Ask(dialog) => self.chat_dialog = Some(dialog),
            Action::Fold(key) => {
                if !self.settings.collapsed.remove(&key) {
                    self.settings.collapsed.insert(key);
                }
                self.settings.save();
            }
            Action::DropCatalog(name) => {
                self.settings.catalogs.retain(|c| *c != name);
                self.settings.chat_catalog.retain(|_, c| *c != name);
                self.settings.save();
            }
        }
    }

    pub fn chat_dialog_window(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.chat_dialog else { return };
        let (mut ok, mut cancel) = (false, false);
        let modal = egui::Modal::new(egui::Id::NULL.with("chat-dialog")).show(ctx, |ui| {
            ui.set_width(400.0);
            let (heading, button) = match dialog {
                ChatDialog::Rename { .. } => ("Nazwa rozmowy", "Zapisz"),
                ChatDialog::NewCatalog { .. } => ("Nowy katalog", "Utwórz"),
                ChatDialog::RenameCatalog { .. } => ("Nazwa katalogu", "Zapisz"),
                ChatDialog::Delete { .. } => ("Usunąć rozmowę?", "Usuń"),
            };
            ui.label(RichText::new(heading).size(18.0).strong());
            match dialog {
                ChatDialog::Rename { text, .. }
                | ChatDialog::NewCatalog { text, .. }
                | ChatDialog::RenameCatalog { text, .. } => {
                    let edit = ui.add(
                        egui::TextEdit::singleline(text).hint_text("np. Gry").desired_width(f32::INFINITY),
                    );
                    if ui.memory(|m| m.focused().is_none()) {
                        edit.request_focus();
                    }
                    ok = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                }
                ChatDialog::Delete { title, .. } => {
                    ui.label(format!("„{title}” zniknie z listy, a zapis czatu trafi do Kosza."));
                    ui.label(RichText::new("Pliki projektu zostają.").color(theme::MUTED));
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ok |= theme::primary(ui, button).clicked();
                cancel = fx::button(ui, "Anuluj").clicked();
            });
        });
        if cancel || modal.should_close() {
            self.chat_dialog = None;
            return;
        }
        if !ok {
            return;
        }
        match self.chat_dialog.take() {
            Some(ChatDialog::Rename { ids, text }) => self.settings.rename_chat(&ids, text.trim()),
            Some(ChatDialog::NewCatalog { ids, text }) => {
                let name = text.trim().to_string();
                if !name.is_empty() {
                    if !self.settings.catalogs.contains(&name) {
                        self.settings.catalogs.push(name.clone());
                    }
                    self.settings.move_chat(&ids, Some(&name));
                }
            }
            Some(ChatDialog::RenameCatalog { old, text }) => {
                let new = text.trim();
                if !new.is_empty() && !self.settings.catalogs.iter().any(|c| c == new) {
                    self.settings.rename_catalog(&old, new);
                }
            }
            Some(ChatDialog::Delete { ids, open, .. }) => {
                // najpierw zamykamy (zamknięcie jeszcze raz zapisuje czat), potem plik do Kosza
                if let Some((root, i)) = open {
                    self.close_chat(&root, i);
                    self.home = self.terminals.is_empty();
                }
                for id in &ids {
                    let file = store::dir().join(format!("{id}.json"));
                    if file.is_file() && trash::delete(&file).is_err() {
                        self.status = "Nie udało się przenieść zapisu do Kosza; czat tylko ukryłem.".into();
                    }
                }
                self.settings.hidden_chats.extend(ids);
            }
            None => {}
        }
        self.settings.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_and_names_follow_every_id() {
        let mut s = Settings::default();
        let ids = vec!["chat-1".to_string(), "ses-2".to_string()];
        s.catalogs.push("Gry".into());
        s.move_chat(&ids, Some("Gry"));
        s.rename_chat(&ids, "Snake");
        let only_session = ids[1..].to_vec();
        assert_eq!(s.catalog_of(&only_session).map(String::as_str), Some("Gry"));
        assert_eq!(s.chat_name(&only_session).map(String::as_str), Some("Snake"));
        s.rename_catalog("Gry", "Gierki");
        assert_eq!(s.catalog_of(&ids).map(String::as_str), Some("Gierki"));
        s.move_chat(&ids, None);
        assert!(s.catalog_of(&ids).is_none());
    }
}
