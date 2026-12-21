//! Konta: czy dane AI jest zainstalowane i zalogowane, przyciski do tego oraz limity.

use crate::session::{Body, Session};
use crate::term::Terminal;
use crate::usage::Report;
use crate::{agents, fx, limits, theme, App};
use eframe::egui::{self, Align, Layout, RichText};
use std::path::PathBuf;

/// Narzędzie, argumenty logowania i polecenie instalacji dla PowerShella.
const TOOLS: [(&str, &[&str], &str); 4] = [
    ("Claude Code", &["auth", "login"], "irm https://claude.ai/install.ps1 | iex"),
    // instalator Codexa na części komputerów nie umie odczytać architektury, więc podajemy ją sami
    (
        "Codex",
        &["login"],
        "iex (irm https://chatgpt.com/codex/install.ps1).Replace('[System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture', \"'X64'\")",
    ),
    ("OpenCode", &["auth", "login"], "npm install -g opencode-ai"),
    ("Antigravity", &["login"], "irm https://antigravity.google/cli/install.ps1 | iex"),
];

impl App {
    pub fn tool_paths(&self) -> std::collections::HashMap<&'static str, PathBuf> {
        self.agents.iter().map(|a| (a.name, a.exe.clone())).collect()
    }

    /// Szuka narzędzi od nowa i sprawdza logowania.
    pub fn rescan(&mut self, ctx: &egui::Context) {
        let old = std::mem::replace(&mut self.agents, agents::detect(ctx));
        for a in &mut self.agents {
            if let Some(before) = old.iter().find(|b| b.name == a.name) {
                a.selected = before.selected.clone();
                a.effort = before.effort.clone();
            }
        }
        self.pick = self.pick.min(self.agents.len().saturating_sub(1));
        self.auth.refresh(self.tool_paths());
    }

    /// Okienko terminala wewnątrz programu, np. do logowania.
    fn console(&mut self, ctx: &egui::Context, title: &str, exe: &std::path::Path, args: &[String]) {
        match Terminal::spawn(ctx, exe, args, &self.project.root) {
            Ok(t) => {
                let body = Body::Term(Box::new(t));
                self.terminals.push(Session::new(title.into(), "PowerShell", Some(title.into()), body));
                self.active_term = self.terminals.len() - 1;
                self.home = false;
                self.overview = false;
                self.show_usage = false;
            }
            Err(e) => self.status = format!("Nie udało się otworzyć: {e}"),
        }
    }

    pub fn log_in(&mut self, ctx: &egui::Context, name: &str) {
        let Some((name, args, _)) = TOOLS.into_iter().find(|t| t.0 == name) else { return };
        let Some(exe) = self.agents.iter().find(|a| a.name == name).map(|a| a.exe.clone()) else { return };
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        self.console(ctx, &format!("Logowanie: {name}"), &exe, &args);
        self.status = "Dokończ logowanie w przeglądarce, a potem kliknij „Sprawdź ponownie”.".into();
    }

    /// Wpisuje polecenie instalacji; uruchamia je dopiero Enter użytkownika.
    pub fn install(&mut self, ctx: &egui::Context, name: &str) {
        let Some((name, _, command)) = TOOLS.into_iter().find(|t| t.0 == name) else { return };
        let Some(shell) = self.agents.iter().find(|a| a.name == "PowerShell").map(|a| a.exe.clone()) else { return };
        self.console(ctx, &format!("Instalacja: {name}"), &shell, &[]);
        if let Some(s) = self.terminals.last_mut() {
            s.type_text(command);
        }
        self.status = "Naciśnij Enter, żeby zainstalować. Potem kliknij „Sprawdź ponownie” w Kontach.".into();
    }

    pub fn accounts_section(&mut self, ui: &mut egui::Ui, report: &Report) {
        let logins = self.auth.logins.lock().unwrap().clone();
        let (mut login, mut install, mut rescan) = (None, None, false);
        ui.horizontal(|ui| {
            theme::heading(ui, "KONTA I LIMITY");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                rescan = fx::button(ui, "Sprawdź ponownie").clicked();
            });
        });
        for (name, _, _) in TOOLS {
            let found = self.agents.iter().any(|a| a.name == name);
            let account = logins.0.get(name);
            ui.horizontal(|ui| {
                fx::dot(ui, theme::brand(name));
                ui.label(RichText::new(name).strong());
                let (text, color) = match account {
                    _ if !found => ("nie zainstalowane".to_string(), theme::MUTED),
                    Some(l) if l.logged_in && l.detail.is_empty() => ("zalogowane".into(), theme::ADDED),
                    Some(l) if l.logged_in => (format!("zalogowane · {}", l.detail), theme::ADDED),
                    Some(_) => ("niezalogowane".into(), theme::CHANGED),
                    None => ("sprawdzam…".into(), theme::MUTED),
                };
                ui.label(RichText::new(text).size(12.5).color(color));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !found {
                        if theme::primary(ui, "Zainstaluj").clicked() {
                            install = Some(name);
                        }
                    } else {
                        let signed = account.is_some_and(|l| l.logged_in);
                        // OpenCode łączy kolejne konta, więc „Zaloguj” zostaje zawsze
                        let label = if signed && name != "OpenCode" { "Zmień konto" } else { "Zaloguj" };
                        let button = if signed { fx::button(ui, label) } else { theme::primary(ui, label) };
                        if button.clicked() {
                            login = Some(name);
                        }
                    }
                });
            });
            if found && name != "OpenCode" {
                limits(ui, report, name);
            }
            ui.add_space(6.0);
        }
        if rescan {
            self.rescan(ui.ctx());
        }
        if let Some(name) = login {
            self.log_in(ui.ctx(), name);
        }
        if let Some(name) = install {
            self.install(ui.ctx(), name);
        }
    }
}
