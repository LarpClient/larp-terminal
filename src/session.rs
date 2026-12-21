//! Jedna otwarta rozmowa: czat albo, dla pozostałych narzędzi, terminal.

use crate::agents::Agent;
use crate::talk::Talk;
use crate::term::Terminal;
use eframe::egui;

pub enum Body {
    Talk(Box<Talk>),
    Term(Box<Terminal>),
}

pub struct Session {
    pub title: String,
    /// Nazwa asystenta i pierwsze polecenie (do listy rozmów).
    pub agent: String,
    pub topic: Option<String>,
    pub body: Body,
    /// Czy ustawić kursor w polu tej rozmowy.
    focus: bool,
}

impl Session {
    pub fn new(title: String, agent: &str, topic: Option<String>, body: Body) -> Self {
        Self { title, agent: agent.into(), topic, body, focus: true }
    }

    pub fn focus(&mut self) {
        self.focus = true;
    }

    pub fn busy(&self) -> bool {
        match &self.body {
            Body::Talk(t) => t.busy(),
            Body::Term(t) => t.busy(),
        }
    }

    /// Czy któryś model czeka na odpowiedź użytkownika.
    pub fn asking(&self) -> bool {
        match &self.body {
            Body::Talk(t) => t.seats.iter().any(|s| !s.state.lock().unwrap().asks.is_empty()),
            Body::Term(_) => false,
        }
    }

    /// Czy to właśnie ta rozmowa (po numerze czatu albo sesji).
    pub fn holds(&self, id: &str) -> bool {
        match &self.body {
            Body::Talk(t) => t.holds(id),
            Body::Term(_) => false,
        }
    }

    pub fn ids(&self) -> Vec<String> {
        match &self.body {
            Body::Talk(t) => t.ids(),
            Body::Term(_) => Vec::new(),
        }
    }

    pub fn exited(&mut self) -> bool {
        match &mut self.body {
            Body::Talk(_) => false,
            Body::Term(t) => t.exited(),
        }
    }

    pub fn just_finished(&mut self) -> bool {
        match &mut self.body {
            Body::Talk(t) => t.just_finished(),
            Body::Term(t) => t.just_finished(),
        }
    }

    /// Dopisuje tekst do pola bez wysyłania.
    pub fn type_text(&mut self, text: &str) {
        match &mut self.body {
            Body::Talk(t) => t.input.push_str(text),
            Body::Term(t) => t.type_text(text),
        }
        self.focus = true;
    }

    pub fn paste(&mut self, text: &str) {
        match &mut self.body {
            Body::Talk(t) => t.input.push_str(text),
            Body::Term(t) => t.paste(text),
        }
        self.focus = true;
    }

    /// Wiadomości z kolejki ruszają także wtedy, gdy rozmowy nie widać.
    pub fn pump(&mut self, ctx: &egui::Context) {
        if let Body::Talk(t) = &mut self.body {
            t.pump(ctx);
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, agents: &[Agent]) {
        let focus = std::mem::take(&mut self.focus);
        match &mut self.body {
            Body::Talk(t) => {
                crate::talk_view::show(ui, t, agents, focus);
                self.agent.clone_from(&t.seats[0].agent);
            }
            Body::Term(t) => {
                t.focus_next |= focus;
                t.ui(ui);
            }
        }
    }
}
