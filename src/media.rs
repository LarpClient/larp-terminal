//! "Co teraz leci": systemowe sterowanie multimediami Windows.
//! Widać tu wszystko, co pokazuje panel multimediów: Larpify, Spotify, YouTube w przeglądarce.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    /// 0..1, gdy odtwarzacz podaje czas.
    pub progress: Option<f32>,
}

#[derive(Clone, Copy)]
pub enum Command {
    Previous,
    Toggle,
    Next,
}

static SHOWN: AtomicBool = AtomicBool::new(true);

/// Czy pasek muzyki jest włączony w ustawieniach.
pub fn show(on: bool) {
    SHOWN.store(on, Ordering::Relaxed);
}

pub struct Media {
    pub track: Arc<Mutex<Option<Track>>>,
    commands: Sender<Command>,
}

impl Media {
    pub fn start(ctx: &eframe::egui::Context) -> Self {
        let track = Arc::new(Mutex::new(None));
        let (commands, inbox) = channel::<Command>();
        let shared = track.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let Ok(manager) = Manager::RequestAsync().and_then(|op| op.join()) else { return };
            let mut playing_now = false;
            loop {
                // gdy nic nie gra, zaglądamy rzadziej
                let wait = if playing_now { 1000 } else { 3000 };
                match inbox.recv_timeout(Duration::from_millis(wait)) {
                    Ok(command) => {
                        if let Some(s) = pick(&manager) {
                            let _ = match command {
                                Command::Previous => s.TrySkipPreviousAsync().and_then(|o| o.join()),
                                Command::Toggle => s.TryTogglePlayPauseAsync().and_then(|o| o.join()),
                                Command::Next => s.TrySkipNextAsync().and_then(|o| o.join()),
                            };
                            std::thread::sleep(Duration::from_millis(250));
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                if !SHOWN.load(Ordering::Relaxed) || crate::past::paused() {
                    playing_now = false;
                    continue;
                }
                let now = pick(&manager).and_then(|s| describe(&s));
                playing_now = now.as_ref().is_some_and(|t| t.playing);
                let mut current = shared.lock().unwrap();
                if *current != now {
                    *current = now;
                    ctx.request_repaint();
                }
            }
        });
        Self { track, commands }
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

fn playing(s: &Session) -> bool {
    s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|st| st == Status::Playing)
}

/// Najpierw to, co faktycznie gra; potem sesja wybrana przez Windows.
fn pick(manager: &Manager) -> Option<Session> {
    let current = manager.GetCurrentSession().ok();
    if current.as_ref().is_some_and(playing) {
        return current;
    }
    manager
        .GetSessions()
        .ok()
        .and_then(|list| list.into_iter().find(playing))
        .or(current)
}

fn describe(s: &Session) -> Option<Track> {
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().ok()?.to_string();
    if title.is_empty() {
        return None;
    }
    let progress = s.GetTimelineProperties().ok().and_then(|t| {
        let end = t.EndTime().ok()?.Duration;
        let pos = t.Position().ok()?.Duration;
        // co pół procenta: drobniejsze zmiany i tak nie są widoczne na pasku
        (end > 0).then(|| ((pos as f32 / end as f32).clamp(0.0, 1.0) * 200.0).round() / 200.0)
    });
    Some(Track {
        title,
        artist: props.Artist().map(|a| a.to_string()).unwrap_or_default(),
        app: friendly(&s.SourceAppUserModelId().map(|a| a.to_string()).unwrap_or_default()),
        playing: playing(s),
        progress,
    })
}

fn friendly(id: &str) -> String {
    let lower = id.to_lowercase();
    for (needle, name) in [
        ("larpify", "Larpify"),
        ("spotify", "Spotify"),
        ("brave", "Brave"),
        ("chrome", "Chrome"),
        ("firefox", "Firefox"),
        ("308046b0af4a39cb", "Firefox"),
        ("librewolf", "LibreWolf"),
        ("msedge", "Edge"),
    ] {
        if lower.contains(needle) {
            return name.into();
        }
    }
    id.trim_end_matches(".exe").to_string()
}
