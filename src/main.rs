//! Rashad Voice — a personal, offline NeuTTS Mini 1 app.
//! Clone my voice once, then type English and hear it in my voice.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod audio;
mod ffi;

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use eframe::egui;
use serde::{Deserialize, Serialize};

const NAVY: egui::Color32 = egui::Color32::from_rgb(10, 18, 38);
const NAVY_PANEL: egui::Color32 = egui::Color32::from_rgb(16, 27, 54);
const NAVY_LIGHT: egui::Color32 = egui::Color32::from_rgb(26, 40, 76);
const RED: egui::Color32 = egui::Color32::from_rgb(220, 38, 38);
const RED_DARK: egui::Color32 = egui::Color32::from_rgb(168, 24, 24);
const TEXT: egui::Color32 = egui::Color32::from_rgb(235, 240, 250);
const MUTED: egui::Color32 = egui::Color32::from_rgb(150, 165, 195);

const CLONE_SCRIPT: &str = "Hello, my name is Rashad. I enjoy learning new things, \
speaking clearly, and sharing my ideas with people around the world.";

#[derive(Clone, Debug)]
struct VoiceChoice {
    name: String,
    path: PathBuf,
    transcript: String,
    cloned: bool,
}

#[derive(Serialize, Deserialize)]
struct VoiceMeta {
    name: String,
    transcript: String,
    file: String,
}

enum JobResult {
    ModelReady(Result<String, String>),
    Synthesized(Result<Vec<f32>, String>),
    VoiceCreated(Result<(VoiceChoice, Vec<String>), String>),
}

struct Paths {
    root: PathBuf,
    backbone: PathBuf,
    decoder: PathBuf,
    encoder: PathBuf,
    data_dir: PathBuf,
    preset_voices: PathBuf,
    user_voices: PathBuf,
}

fn find_paths() -> Paths {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let candidates = [
        std::env::var_os("RASHAD_VOICE_HOME").map(PathBuf::from),
        Some(exe_dir.clone()),
        exe_dir.parent().map(|p| p.to_path_buf()),
        std::env::current_dir().ok(),
    ];
    let root = candidates
        .into_iter()
        .flatten()
        .find(|dir| dir.join("models/neutts-backbone-q8_0.gguf").exists())
        .unwrap_or(exe_dir);
    let models = root.join("models");
    let data_dir = if models.join("neutts-data").exists() {
        models.join("neutts-data")
    } else {
        root.join("neutts-data")
    };
    let user_voices = directories::ProjectDirs::from("", "", "RashadVoice")
        .map(|d| d.data_dir().join("voices"))
        .unwrap_or_else(|| root.join("my-voices"));
    Paths {
        backbone: models.join("neutts-backbone-q8_0.gguf"),
        decoder: models.join("neutts-decoder-q8_0.gguf"),
        encoder: models.join("neutts-voice-encoder-q8_0.gguf"),
        preset_voices: root.join("voices"),
        root,
        data_dir,
        user_voices,
    }
}

fn load_voices(paths: &Paths) -> Vec<VoiceChoice> {
    let mut voices = Vec::new();
    // My cloned voices first.
    if let Ok(entries) = std::fs::read_dir(&paths.user_voices) {
        let mut metas: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        metas.sort();
        for meta_path in metas {
            if let Ok(text) = std::fs::read_to_string(&meta_path) {
                if let Ok(meta) = serde_json::from_str::<VoiceMeta>(&text) {
                    let path = paths.user_voices.join(&meta.file);
                    if path.exists() {
                        voices.push(VoiceChoice {
                            name: meta.name,
                            path,
                            transcript: meta.transcript,
                            cloned: true,
                        });
                    }
                }
            }
        }
    }
    // Built-in English voices as backup.
    for (name, file, transcript) in [
        (
            "Amelia (built-in)",
            "amelia.mtv",
            "It is part of the National Underground Railroad Network",
        ),
        (
            "Oscar (built-in)",
            "oscar.mtv",
            "Bitcoin mining can be done with graphics cards",
        ),
    ] {
        let path = paths.preset_voices.join(file);
        if path.exists() {
            voices.push(VoiceChoice {
                name: name.to_string(),
                path,
                transcript: transcript.to_string(),
                cloned: false,
            });
        }
    }
    voices
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Speak,
    Clone,
}

struct App {
    paths: Paths,
    engine: Arc<Mutex<Option<ffi::Engine>>>,
    tx: Sender<JobResult>,
    rx: Receiver<JobResult>,
    tab: Tab,
    model_status: String,
    model_ready: bool,
    busy: Option<String>,
    status: String,
    error: Option<String>,

    text: String,
    voices: Vec<VoiceChoice>,
    voice_idx: usize,
    british: bool,
    speed: f32,
    raw_samples: Option<Vec<f32>>,
    play_when_ready: bool,

    clone_wav: Option<PathBuf>,
    clone_transcript: String,
    clone_name: String,
    clone_warnings: Vec<String>,

    _stream: Option<rodio::OutputStream>,
    sink: Option<rodio::Sink>,
}

impl App {
    fn new() -> Self {
        let paths = find_paths();
        let voices = load_voices(&paths);
        let (tx, rx) = channel();
        let engine: Arc<Mutex<Option<ffi::Engine>>> = Arc::new(Mutex::new(None));

        // Load the model in the background so the window opens instantly.
        {
            let engine = engine.clone();
            let tx = tx.clone();
            let backbone = paths.backbone.clone();
            let decoder = paths.decoder.clone();
            let data_dir = paths.data_dir.clone();
            std::thread::spawn(move || {
                let result = ffi::Engine::open(&backbone, &decoder, &data_dir).map(|e| {
                    *engine.lock().unwrap() = Some(e);
                    format!("Model ready (NeuTTS {})", ffi::version())
                });
                let _ = tx.send(JobResult::ModelReady(result));
            });
        }

        let has_clone = voices.iter().any(|v| v.cloned);
        Self {
            tab: if has_clone { Tab::Speak } else { Tab::Clone },
            model_status: "Loading the model…".to_string(),
            model_ready: false,
            busy: None,
            status: String::new(),
            error: None,
            text: "Hello! This is my own voice, speaking English.".to_string(),
            voice_idx: 0,
            voices,
            british: false,
            speed: 1.0,
            raw_samples: None,
            play_when_ready: false,
            clone_wav: None,
            clone_transcript: CLONE_SCRIPT.to_string(),
            clone_name: "My voice".to_string(),
            clone_warnings: Vec::new(),
            _stream: None,
            sink: None,
            paths,
            engine,
            tx,
            rx,
        }
    }

    fn poll(&mut self) {
        while let Ok(result) = self.rx.try_recv() {
            match result {
                JobResult::ModelReady(Ok(msg)) => {
                    self.model_ready = true;
                    self.model_status = msg;
                }
                JobResult::ModelReady(Err(e)) => {
                    self.model_status = "Model failed to load".to_string();
                    self.error = Some(format!(
                        "{e}\n\nLooked in: {}",
                        self.paths.root.display()
                    ));
                }
                JobResult::Synthesized(Ok(samples)) => {
                    self.busy = None;
                    let secs = samples.len() as f32 / ffi::SAMPLE_RATE as f32;
                    self.status = format!("Ready — {secs:.1} seconds of speech.");
                    self.raw_samples = Some(samples);
                    if self.play_when_ready {
                        self.play_when_ready = false;
                        self.play();
                    }
                }
                JobResult::Synthesized(Err(e)) => {
                    self.busy = None;
                    self.play_when_ready = false;
                    self.error = Some(e);
                }
                JobResult::VoiceCreated(Ok((voice, warnings))) => {
                    self.busy = None;
                    self.clone_warnings = warnings;
                    self.voices.retain(|v| v.path != voice.path);
                    self.voices.insert(0, voice);
                    self.voice_idx = 0;
                    self.status =
                        "Your voice is cloned. Type something and press Speak.".to_string();
                    self.tab = Tab::Speak;
                }
                JobResult::VoiceCreated(Err(e)) => {
                    self.busy = None;
                    self.error = Some(e);
                }
            }
        }
    }

    fn generate(&mut self, then_play: bool) {
        if !self.model_ready || self.busy.is_some() {
            return;
        }
        let Some(voice) = self.voices.get(self.voice_idx).cloned() else {
            self.error = Some("No voice is available yet. Clone your voice first.".to_string());
            return;
        };
        let chunks = audio::split_text(&self.text, 320);
        if chunks.is_empty() {
            self.error = Some("Type some English text first.".to_string());
            return;
        }
        self.error = None;
        self.busy = Some("Speaking…".to_string());
        self.play_when_ready = then_play;
        let language = if self.british { "en-GB" } else { "en" }.to_string();
        let engine = self.engine.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<Vec<f32>, String> {
                let mut guard = engine.lock().unwrap();
                let engine = guard.as_mut().ok_or("the model is not loaded yet")?;
                let mut all: Vec<f32> = Vec::new();
                for chunk in &chunks {
                    let samples = engine.synthesize(
                        &voice.path.to_string_lossy(),
                        &voice.path,
                        &voice.transcript,
                        chunk,
                        &language,
                        0,
                    )?;
                    if !all.is_empty() {
                        // Short pause between chunks.
                        all.extend(std::iter::repeat(0.0).take(ffi::SAMPLE_RATE as usize / 4));
                    }
                    all.extend(samples);
                }
                Ok(all)
            })();
            let _ = tx.send(JobResult::Synthesized(result));
        });
    }

    fn processed(&self) -> Option<Vec<f32>> {
        self.raw_samples
            .as_ref()
            .map(|s| audio::time_stretch(s, self.speed))
    }

    fn play(&mut self) {
        let Some(samples) = self.processed() else {
            return;
        };
        if self._stream.is_none() {
            match rodio::OutputStream::try_default() {
                Ok((stream, handle)) => {
                    self.sink = rodio::Sink::try_new(&handle).ok();
                    self._stream = Some(stream);
                }
                Err(e) => {
                    self.error = Some(format!("no audio output device: {e}"));
                    return;
                }
            }
        }
        if let Some(sink) = &self.sink {
            sink.stop();
            sink.append(rodio::buffer::SamplesBuffer::new(
                1,
                ffi::SAMPLE_RATE,
                samples,
            ));
            sink.play();
        }
    }

    fn stop(&mut self) {
        if let Some(sink) = &self.sink {
            sink.stop();
        }
    }

    fn download(&mut self) {
        let Some(samples) = self.processed() else {
            self.generate(false);
            self.status = "Generating first — press Download again when it is ready.".to_string();
            return;
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("WAV audio", &["wav"])
            .set_file_name("speech.wav")
            .save_file()
        {
            match audio::write_wav(&path, &samples, ffi::SAMPLE_RATE) {
                Ok(()) => self.status = format!("Saved to {}", path.display()),
                Err(e) => self.error = Some(e),
            }
        }
    }

    fn create_voice(&mut self) {
        if !self.model_ready || self.busy.is_some() {
            return;
        }
        let Some(wav) = self.clone_wav.clone() else {
            self.error = Some("Choose the WAV recording of your voice first.".to_string());
            return;
        };
        let transcript = self.clone_transcript.trim().to_string();
        if transcript.is_empty() {
            self.error =
                Some("Write exactly what you say in the recording.".to_string());
            return;
        }
        let name = if self.clone_name.trim().is_empty() {
            "My voice".to_string()
        } else {
            self.clone_name.trim().to_string()
        };
        self.error = None;
        self.clone_warnings.clear();
        self.busy = Some("Cloning your voice…".to_string());

        let encoder = self.paths.encoder.clone();
        let user_voices = self.paths.user_voices.clone();
        let engine = self.engine.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<(VoiceChoice, Vec<String>), String> {
                let (samples, rate) = audio::read_wav_mono(&wav)?;
                let secs = samples.len() as f32 / rate as f32;
                if !(8_000..=192_000).contains(&rate) {
                    return Err(format!(
                        "the recording is {rate} Hz; it must be between 8000 and 192000 Hz"
                    ));
                }
                if secs < 2.0 {
                    return Err(format!(
                        "the recording is only {secs:.1} seconds; record 5 to 8 seconds"
                    ));
                }
                std::fs::create_dir_all(&user_voices)
                    .map_err(|e| format!("could not create the voices folder: {e}"))?;
                let slug: String = name
                    .to_lowercase()
                    .chars()
                    .map(|c| if c.is_alphanumeric() { c } else { '-' })
                    .collect();
                let file = format!("{slug}.mtv");
                let out_path = user_voices.join(&file);
                let warnings = {
                    let mut guard = engine.lock().unwrap();
                    let engine = guard.as_mut().ok_or("the model is not loaded yet")?;
                    engine.create_voice(&encoder, &samples, rate, &transcript, &out_path)?
                };
                let meta = VoiceMeta {
                    name: name.clone(),
                    transcript: transcript.clone(),
                    file: file.clone(),
                };
                let meta_path = user_voices.join(format!("{slug}.json"));
                std::fs::write(
                    &meta_path,
                    serde_json::to_string_pretty(&meta).unwrap_or_default(),
                )
                .map_err(|e| format!("could not save the voice details: {e}"))?;
                Ok((
                    VoiceChoice {
                        name,
                        path: out_path,
                        transcript,
                        cloned: true,
                    },
                    ffi::warning_texts(warnings)
                        .into_iter()
                        .map(str::to_string)
                        .collect(),
                ))
            })();
            let _ = tx.send(JobResult::VoiceCreated(result));
        });
    }

    fn speak_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("English text").color(MUTED));
        ui.add(
            egui::TextEdit::multiline(&mut self.text)
                .desired_rows(6)
                .desired_width(f32::INFINITY)
                .hint_text("Type English here…"),
        );
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Voice").color(MUTED));
            let current = self
                .voices
                .get(self.voice_idx)
                .map(|v| v.name.clone())
                .unwrap_or_else(|| "No voice yet".to_string());
            egui::ComboBox::from_id_salt("voice")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (i, voice) in self.voices.iter().enumerate() {
                        ui.selectable_value(&mut self.voice_idx, i, &voice.name);
                    }
                });
            ui.checkbox(&mut self.british, "British numbers & dates");
        });
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Speed").color(MUTED));
            ui.add(
                egui::Slider::new(&mut self.speed, 0.5..=2.0)
                    .step_by(0.05)
                    .suffix("×"),
            );
            if ui.button("1×").clicked() {
                self.speed = 1.0;
            }
        });
        ui.add_space(14.0);

        let ready = self.model_ready && self.busy.is_none();
        ui.horizontal(|ui| {
            let speak = egui::Button::new(
                egui::RichText::new("▶  Speak").size(17.0).color(egui::Color32::WHITE),
            )
            .fill(RED)
            .min_size(egui::vec2(150.0, 42.0));
            if ui.add_enabled(ready, speak).clicked() {
                self.generate(true);
            }
            let stop = egui::Button::new(egui::RichText::new("■  Stop").size(15.0))
                .fill(NAVY_LIGHT)
                .min_size(egui::vec2(100.0, 42.0));
            if ui.add(stop).clicked() {
                self.stop();
            }
            let download = egui::Button::new(
                egui::RichText::new("⬇  Download WAV")
                    .size(15.0)
                    .color(egui::Color32::WHITE),
            )
            .fill(RED_DARK)
            .min_size(egui::vec2(170.0, 42.0));
            if ui.add_enabled(ready, download).clicked() {
                self.download();
            }
        });

        if self.voices.iter().all(|v| !v.cloned) {
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(
                    "Tip: clone your own voice in the “Clone my voice” tab — \
                     it takes one short recording.",
                )
                .color(MUTED),
            );
        }
    }

    fn clone_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(
            egui::RichText::new(
                "Record yourself reading this text in English — 5 to 8 seconds, \
                 a quiet room, your natural voice. Save it as a WAV file \
                 (your phone's voice recorder works), then choose it below.",
            )
            .color(TEXT),
        );
        ui.add_space(8.0);
        egui::Frame::default()
            .fill(NAVY_LIGHT)
            .corner_radius(8.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.label(egui::RichText::new(CLONE_SCRIPT).size(16.0).color(TEXT));
            });
        if ui.button("Copy this text").clicked() {
            ui.ctx().copy_text(CLONE_SCRIPT.to_string());
        }
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            let choose = egui::Button::new(
                egui::RichText::new("Choose my recording (.wav)")
                    .color(egui::Color32::WHITE),
            )
            .fill(RED)
            .min_size(egui::vec2(230.0, 38.0));
            if ui.add(choose).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("WAV audio", &["wav"])
                    .pick_file()
                {
                    self.clone_wav = Some(path);
                }
            }
            if let Some(path) = &self.clone_wav {
                ui.label(
                    egui::RichText::new(
                        path.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    )
                    .color(MUTED),
                );
            }
        });
        ui.add_space(10.0);

        ui.label(
            egui::RichText::new("Exactly what you say in the recording").color(MUTED),
        );
        ui.add(
            egui::TextEdit::multiline(&mut self.clone_transcript)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Voice name").color(MUTED));
            ui.text_edit_singleline(&mut self.clone_name);
        });
        ui.add_space(14.0);

        let ready = self.model_ready && self.busy.is_none();
        let create = egui::Button::new(
            egui::RichText::new("Clone my voice")
                .size(17.0)
                .color(egui::Color32::WHITE),
        )
        .fill(RED)
        .min_size(egui::vec2(200.0, 42.0));
        if ui.add_enabled(ready, create).clicked() {
            self.create_voice();
        }

        if !self.clone_warnings.is_empty() {
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("The voice was made, but note:").color(MUTED),
            );
            for warning in &self.clone_warnings {
                ui.label(egui::RichText::new(format!("• {warning}")).color(MUTED));
            }
        }
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(
                "Everything happens on this computer. Your recording and voice never leave it.",
            )
            .color(MUTED)
            .small(),
        );
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        if self.busy.is_some() || !self.model_ready {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }

        let frame = egui::Frame::default().fill(NAVY).inner_margin(18.0);
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("🎙 Rashad Voice")
                        .size(24.0)
                        .strong()
                        .color(TEXT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(&self.model_status).color(MUTED).small());
                });
            });
            ui.add_space(12.0);

            ui.horizontal(|ui| {
                for (tab, label) in [(Tab::Speak, "Speak"), (Tab::Clone, "Clone my voice")] {
                    let selected = self.tab == tab;
                    let button = egui::Button::new(
                        egui::RichText::new(label)
                            .size(15.0)
                            .color(if selected { egui::Color32::WHITE } else { TEXT }),
                    )
                    .fill(if selected { RED } else { NAVY_PANEL })
                    .min_size(egui::vec2(150.0, 36.0));
                    if ui.add(button).clicked() {
                        self.tab = tab;
                    }
                }
            });
            ui.add_space(14.0);

            egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
                Tab::Speak => self.speak_tab(ui),
                Tab::Clone => self.clone_tab(ui),
            });

            ui.add_space(10.0);
            if let Some(busy) = &self.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new(busy).color(MUTED));
                });
            } else if !self.status.is_empty() {
                ui.label(egui::RichText::new(&self.status).color(MUTED));
            }
            if let Some(error) = &self.error {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(error).color(egui::Color32::from_rgb(255, 140, 140)));
            }
        });
    }
}

fn style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = NAVY;
    visuals.window_fill = NAVY_PANEL;
    visuals.extreme_bg_color = NAVY_PANEL;
    visuals.widgets.noninteractive.bg_fill = NAVY_PANEL;
    visuals.widgets.inactive.bg_fill = NAVY_LIGHT;
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(36, 54, 100);
    visuals.widgets.active.bg_fill = RED_DARK;
    visuals.selection.bg_fill = RED_DARK;
    visuals.override_text_color = Some(TEXT);
    ctx.set_visuals(visuals);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 8.0);
    ctx.set_style(style);
}

fn window_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Rashad Voice")
        .with_inner_size([760.0, 620.0])
        .with_min_inner_size([560.0, 480.0]);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Rashad Voice",
        options,
        Box::new(|cc| {
            style(&cc.egui_ctx);
            Ok(Box::new(App::new()))
        }),
    )
}
