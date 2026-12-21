//! Mówienie zamiast pisania: nagranie z mikrofonu i rozpoznanie go modelem Whisper na tym komputerze.
//! Nic nie wychodzi do sieci, a pliku z dźwiękiem nie zapisujemy.

use crate::{fx, theme};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use eframe::egui::{self, Color32, RichText, Sense, Stroke, Vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

const MODEL: &str = "ggml-small-q5_1.bin";
const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin";
const RATE: u32 = 16_000;
/// Najdłuższe jedno nagranie.
const LIMIT: Duration = Duration::from_secs(120);

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Recording,
    Working,
    Downloading,
}

#[derive(Default)]
struct Shared {
    phase: Phase,
    /// Pole, do którego trafi rozpoznany tekst.
    field: Option<egui::Id>,
    text: Option<String>,
    note: Option<String>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { phase: Phase::Idle, field: None, text: None, note: None });
static STOP: AtomicBool = AtomicBool::new(false);
/// Model wczytujemy raz, przy pierwszym użyciu.
static BRAIN: Mutex<Option<Arc<WhisperContext>>> = Mutex::new(None);

pub fn model_path() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    home.join(".larp-terminal").join("models").join(MODEL)
}

fn finish(ctx: &egui::Context, result: Result<String, String>) {
    let mut s = SHARED.lock().unwrap();
    s.phase = Phase::Idle;
    match result {
        Ok(text) => s.text = Some(text),
        Err(note) => s.note = Some(note),
    }
    drop(s);
    ctx.request_repaint();
}

fn listen<T>(device: &cpal::Device, config: cpal::StreamConfig, sound: Arc<Mutex<Vec<f32>>>) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &_| {
                let mut sound = sound.lock().unwrap();
                // kanały uśredniamy do jednego
                for frame in data.chunks(channels) {
                    let sum: f32 = frame.iter().map(|s| f32::from_sample(*s)).sum();
                    sound.push(sum / channels as f32);
                }
            },
            |_| {},
            None,
        )
        .map_err(|e| format!("Mikrofon: {e}"))
}

/// Nagrywa do `STOP` i zwraca dźwięk w 16 kHz, jednym kanałem.
fn record() -> Result<Vec<f32>, String> {
    let device = cpal::default_host().default_input_device().ok_or("Nie widzę mikrofonu.")?;
    let supported = device.default_input_config().map_err(|e| format!("Mikrofon: {e}"))?;
    let rate = supported.sample_rate();
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let sound: Arc<Mutex<Vec<f32>>> = Arc::default();
    let stream = match format {
        SampleFormat::F32 => listen::<f32>(&device, config, sound.clone()),
        SampleFormat::I16 => listen::<i16>(&device, config, sound.clone()),
        SampleFormat::I32 => listen::<i32>(&device, config, sound.clone()),
        SampleFormat::U16 => listen::<u16>(&device, config, sound.clone()),
        other => Err(format!("Mikrofon w nieobsługiwanym formacie: {other}")),
    }?;
    stream.play().map_err(|e| format!("Mikrofon: {e}"))?;
    let start = Instant::now();
    while !STOP.load(Ordering::Relaxed) && start.elapsed() < LIMIT {
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(stream);
    let sound = std::mem::take(&mut *sound.lock().unwrap());
    Ok(resample(&sound, rate))
}

fn resample(sound: &[f32], rate: u32) -> Vec<f32> {
    if rate == RATE || sound.is_empty() {
        return sound.to_vec();
    }
    let step = f64::from(rate) / f64::from(RATE);
    let length = (sound.len() as f64 / step) as usize;
    (0..length)
        .map(|i| {
            // średnia z próbek przypadających na jedną nową
            let from = (i as f64 * step) as usize;
            let to = (((i + 1) as f64 * step) as usize).clamp(from + 1, sound.len());
            sound[from..to].iter().sum::<f32>() / (to - from) as f32
        })
        .collect()
}

/// Model zajmuje kilkaset MB, więc po 5 minutach bez dyktowania go zwalniamy.
fn unload_later() {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let turn = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(300));
        if LAST.load(Ordering::Relaxed) == turn {
            BRAIN.lock().unwrap().take();
        }
    });
}

fn brain() -> Result<Arc<WhisperContext>, String> {
    let mut brain = BRAIN.lock().unwrap();
    if let Some(context) = brain.as_ref() {
        return Ok(context.clone());
    }
    let path = model_path();
    let context = WhisperContext::new_with_params(&path, WhisperContextParameters::default())
        .map_err(|e| format!("Nie mogę wczytać modelu mowy: {e}"))?;
    let context = Arc::new(context);
    *brain = Some(context.clone());
    Ok(context)
}

/// Zamienia nagranie (16 kHz, jeden kanał) na tekst po polsku.
pub fn recognize(mut sound: Vec<f32>) -> Result<String, String> {
    let loudest = sound.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    if sound.len() < RATE as usize / 3 || loudest < 0.01 {
        // na ciszy model potrafi zmyślać, więc w ogóle go nie pytamy
        return Err("Nic nie słyszałem. Sprawdź mikrofon i powiedz jeszcze raz.".into());
    }
    sound.resize(sound.len().max(RATE as usize + RATE as usize / 5), 0.0);
    let mut state = brain()?.create_state().map_err(|e| e.to_string())?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).clamp(2, 8);
    params.set_n_threads(threads as i32);
    params.set_language(Some("pl"));
    // model zawsze liczy 30 s; dla krótszych wypowiedzi analizujemy tylko tyle, ile trzeba
    let frames = sound.len() as u32 / RATE * 50 + 256;
    params.set_audio_ctx(frames.min(1500) as i32);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    state.full(params, &sound).map_err(|e| format!("Nie udało się rozpoznać: {e}"))?;
    let mut text = String::new();
    for segment in state.as_iter() {
        text.push_str(&segment.to_str_lossy().map_err(|e| e.to_string())?);
    }
    let text = text.trim().to_string();
    unload_later();
    if text.is_empty() {
        Err("Nie zrozumiałem. Powiedz jeszcze raz.".into())
    } else {
        Ok(text)
    }
}

fn start(ctx: &egui::Context, field: egui::Id) {
    STOP.store(false, Ordering::Relaxed);
    *SHARED.lock().unwrap() = Shared { phase: Phase::Recording, field: Some(field), text: None, note: None };
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = record().and_then(|sound| {
            SHARED.lock().unwrap().phase = Phase::Working;
            ctx.request_repaint();
            recognize(sound)
        });
        finish(&ctx, result);
    });
}

/// Pobiera model wbudowanym w Windows `curl`, najpierw do pliku tymczasowego.
fn download(ctx: &egui::Context) {
    SHARED.lock().unwrap().phase = Phase::Downloading;
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let path = model_path();
        let part = path.with_extension("part");
        let _ = path.parent().map(std::fs::create_dir_all);
        let mut cmd = std::process::Command::new("curl.exe");
        cmd.args(["-sSL", "--fail", "-o"]).arg(&part).arg(URL);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let ok = cmd.status().is_ok_and(|s| s.success()) && std::fs::rename(&part, &path).is_ok();
        let mut s = SHARED.lock().unwrap();
        s.phase = Phase::Idle;
        s.note = Some(if ok {
            "Model pobrany. Kliknij mikrofon i mów.".into()
        } else {
            "Nie udało się pobrać modelu mowy. Sprawdź internet.".into()
        });
        drop(s);
        ctx.request_repaint();
    });
}

/// Mikrofon przy polu `field`: klik zaczyna, drugi klik kończy, a tekst dopisuje się do `input`.
pub fn mic_button(ui: &mut egui::Ui, field: egui::Id, input: &mut String) {
    let (phase_recording, working, note) = {
        let mut s = SHARED.lock().unwrap();
        let mine = s.field == Some(field);
        if mine && let Some(text) = s.text.take() {
            if !input.is_empty() && !input.ends_with(char::is_whitespace) {
                input.push(' ');
            }
            input.push_str(&text);
            ui.memory_mut(|m| m.request_focus(field));
        }
        let busy = matches!(s.phase, Phase::Working | Phase::Downloading);
        (mine && s.phase == Phase::Recording, busy, s.note.clone())
    };

    let asking = egui::Id::NULL.with("speech-model");
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let painter = ui.painter();
    let c = rect.center();
    if phase_recording {
        painter.circle_filled(c, 15.0, theme::REMOVED);
        // kwadrat „stop”
        painter.rect_filled(egui::Rect::from_center_size(c, Vec2::splat(10.0)), 2.0, Color32::WHITE);
        ui.ctx().request_repaint_after(Duration::from_millis(200));
    } else if working {
        ui.put(rect, egui::Spinner::new().size(18.0));
    } else {
        if response.hovered() {
            painter.circle_filled(c, 15.0, Color32::from_white_alpha(22));
        }
        let ink = Stroke::new(1.6, theme::TEXT);
        let body = egui::Rect::from_center_size(c - Vec2::new(0.0, 3.0), Vec2::new(7.0, 12.0));
        painter.rect_stroke(body, 3.5, ink, egui::StrokeKind::Middle);
        let cup = [(-6.5, -2.0), (-5.0, 3.0), (0.0, 5.5), (5.0, 3.0), (6.5, -2.0)];
        painter.add(egui::Shape::line(cup.iter().map(|(x, y)| c + Vec2::new(*x, *y)).collect(), ink));
        painter.line_segment([c + Vec2::new(0.0, 5.5), c + Vec2::new(0.0, 9.0)], ink);
    }
    let tip = if phase_recording {
        "Słucham. Kliknij, żeby skończyć".to_string()
    } else if working {
        "Chwila…".to_string()
    } else {
        note.clone().unwrap_or_else(|| "Kliknij i mów, potem kliknij jeszcze raz".into())
    };
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
    if phase_recording {
        ui.label(RichText::new("Słucham…").size(12.0).color(theme::REMOVED));
    } else if let Some(note) = note {
        ui.label(RichText::new(note.chars().take(60).collect::<String>()).size(11.5).color(theme::CHANGED));
    }

    if response.clicked() {
        if phase_recording {
            STOP.store(true, Ordering::Relaxed);
        } else if !working {
            if model_path().is_file() {
                start(ui.ctx(), field);
            } else {
                ui.data_mut(|d| d.insert_temp(asking, true));
            }
        }
    }

    if !ui.data(|d| d.get_temp(asking).unwrap_or(false)) {
        return;
    }
    let (mut yes, mut no) = (false, false);
    let modal = egui::Modal::new(asking).show(ui.ctx(), |ui| {
        ui.set_width(420.0);
        ui.label(RichText::new("Pobrać model mowy?").size(18.0).strong());
        ui.label("Żeby mówić zamiast pisać, potrzebny jest model Whisper (około 190 MB, z huggingface.co). Pobiera się raz, a potem działa bez internetu.");
        ui.horizontal(|ui| {
            yes = theme::primary(ui, "Pobierz").clicked();
            no = fx::button(ui, "Nie teraz").clicked();
        });
    });
    if yes {
        download(ui.ctx());
    }
    if yes || no || modal.should_close() {
        ui.data_mut(|d| d.remove::<bool>(asking));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_to_16_khz() {
        assert_eq!(resample(&[0.5; 48_000], 48_000).len(), 16_000);
        assert_eq!(resample(&[0.5; 44_100], 44_100).len(), 16_000);
    }

    /// Rozpoznaje plik WAV (16 kHz, mono, 16 bit) wskazany w `LARP_WAV`.
    #[test]
    #[ignore]
    fn recognizes_a_polish_recording() {
        let bytes = std::fs::read(std::env::var("LARP_WAV").unwrap()).unwrap();
        let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        let sound = bytes[data..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0);
        let start = Instant::now();
        let text = recognize(sound.collect()).unwrap();
        println!("rozpoznane w {:.1} s: {text}", start.elapsed().as_secs_f32());
        assert!(text.to_lowercase().contains("stron"), "{text}");
    }
}
