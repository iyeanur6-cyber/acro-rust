use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LangEntry {
    pub code: String,
    pub name: String,
    pub native_name: String,
    pub ocr: String,
    #[serde(default)]
    pub rtl: bool,
    #[serde(default)]
    pub size_mb: Option<f32>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LangManifest {
    pub version: String,
    pub base_url: String,
    pub languages: Vec<LangEntry>,
}

#[derive(Debug, Clone)]
pub enum DownloadState {
    Idle,
    Downloading { progress: f32, label: String },
    Installed,
    Error(String),
}

enum WorkerMsg {
    Progress { code: String, progress: f32, label: String },
    Done { code: String },
    Err { code: String, msg: String },
}

pub struct LanguageManager {
    pub show_window: bool,
    pub active_code: String,
    pub manifest: Vec<LangEntry>,
    pub states: HashMap<String, DownloadState>,
    pub strings: HashMap<String, String>,
    pub status: String,
    tx: Sender<WorkerMsg>,
    rx: Receiver<WorkerMsg>,
}

impl Default for LanguageManager {
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageManager {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        let manifest_json = include_str!("../lang-packs/manifest.json");
        let parsed: Option<LangManifest> = serde_json::from_str(manifest_json).ok();
        let manifest = parsed.map(|m| m.languages).unwrap_or_default();

        let mut states = HashMap::new();
        for entry in &manifest {
            let state = if Self::is_installed(&entry.code, &entry.ocr) {
                DownloadState::Installed
            } else {
                DownloadState::Idle
            };
            states.insert(entry.code.clone(), state);
        }

        Self {
            show_window: false,
            active_code: "en".to_string(),
            manifest,
            states,
            strings: Self::builtin_english(),
            status: "Built-in: English & Bengali".to_string(),
            tx,
            rx,
        }
    }

    pub fn langs_dir() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("acro-rust")
            .join("langs")
    }

    pub fn lang_dir(code: &str) -> PathBuf {
        Self::langs_dir().join(code)
    }

    pub fn ocr_code(code: &str) -> &str {
        match code {
            "en" => "eng",
            "bn" => "ben",
            "de" => "deu",
            "zh" => "chi_sim",
            "ja" => "jpn",
            "ru" => "rus",
            "es" => "spa",
            "pt" => "por",
            "it" => "ita",
            "ar" => "ara",
            "el" => "ell",
            "la" => "lat",
            "hi" => "hin",
            "ta" => "tam",
            "ur" => "urd",
            other => other,
        }
    }

    pub fn is_installed(code: &str, ocr_file: &str) -> bool {
        if code == "en" || code == "bn" {
            return true;
        }
        let dir = Self::lang_dir(code);
        dir.join(ocr_file).exists() || dir.join("ui.json").exists()
    }

    pub fn installed_ocr_options(&self) -> Vec<(String, String)> {
        let mut out = vec![
            ("eng".to_string(), "English".to_string()),
            ("ben".to_string(), "Bengali".to_string()),
            ("eng+ben".to_string(), "Eng+Ben".to_string()),
        ];
        for entry in &self.manifest {
            if matches!(self.states.get(&entry.code), Some(DownloadState::Installed)) {
                let tess_code = Self::ocr_code(&entry.code).to_string();
                if !out.iter().any(|(c, _)| c == &tess_code) {
                    out.push((tess_code, entry.name.clone()));
                }
            }
        }
        out
    }

    /// Translate a UI key with automatic fallback to English.
    #[allow(dead_code)]
    pub fn tr<'a>(&'a self, key: &'a str) -> &'a str {
        self.strings.get(key).map(|s| s.as_str()).unwrap_or(key)
    }

    pub fn set_language(&mut self, code: &str) {
        self.active_code = code.to_string();
        self.strings = match code {
            "en" => Self::builtin_english(),
            "bn" => Self::builtin_bengali(),
            other => {
                let ui_path = Self::lang_dir(other).join("ui.json");
                let mut map = Self::builtin_english();
                if let Ok(raw) = fs::read_to_string(ui_path) {
                    if let Ok(extra) = serde_json::from_str::<HashMap<String, String>>(&raw) {
                        map.extend(extra);
                    }
                }
                map
            }
        };
        self.status = format!("Active language: {}", code.to_uppercase());
    }

    pub fn start_download(&mut self, entry: LangEntry) {
        let code = entry.code.clone();
        self.states.insert(
            code.clone(),
            DownloadState::Downloading {
                progress: 0.1,
                label: "Connecting...".to_string(),
            },
        );
        let tx = self.tx.clone();
        let target_dir = Self::lang_dir(&entry.code);

        thread::spawn(move || {
            if let Err(e) = fs::create_dir_all(&target_dir) {
                let _ = tx.send(WorkerMsg::Err {
                    code,
                    msg: format!("mkdir failed: {e}"),
                });
                return;
            }

            let ui_base = "https://raw.githubusercontent.com/iyeanur6-cyber/acro-rust/feat/v1.5.0-multilingual/lang-packs";
            let ocr_base = "https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/main";
            let ui_url = format!("{ui_base}/{}/ui.json", entry.code);
            let ocr_url = format!("{ocr_base}/{}", entry.ocr);

            let _ = tx.send(WorkerMsg::Progress {
                code: code.clone(),
                progress: 0.35,
                label: format!("Downloading {} UI pack...", entry.name),
            });
            let _ = download_file_curl(&ui_url, &target_dir.join("ui.json"));

            let _ = tx.send(WorkerMsg::Progress {
                code: code.clone(),
                progress: 0.70,
                label: format!("Downloading {} OCR data...", entry.name),
            });
            let tess_dir = Self::langs_dir().join("tessdata");
            let _ = fs::create_dir_all(&tess_dir);
            let _ = download_file_curl(&ocr_url, &tess_dir.join(&entry.ocr));
            match download_file_curl(&ocr_url, &target_dir.join(&entry.ocr)) {
                Ok(()) => {
                    let _ = tx.send(WorkerMsg::Done { code });
                }
                Err(e) => {
                    let _ = tx.send(WorkerMsg::Err {
                        code,
                        msg: format!("Download failed: {e}"),
                    });
                }
            }
        });
    }

    pub fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Progress {
                    code,
                    progress,
                    label,
                } => {
                    self.states
                        .insert(code, DownloadState::Downloading { progress, label });
                }
                WorkerMsg::Done { code } => {
                    self.states.insert(code.clone(), DownloadState::Installed);
                    self.status = format!("Installed language pack: {}", code.to_uppercase());
                }
                WorkerMsg::Err { code, msg } => {
                    self.states.insert(code, DownloadState::Error(msg.clone()));
                    self.status = msg;
                }
            }
        }
    }

    pub fn render_window(&mut self, ctx: &egui::Context, ocr_lang: &mut String) {
        self.poll();
        if !self.show_window {
            return;
        }

        let mut open = self.show_window;
        egui::Window::new("Languages & OCR Packs")
            .open(&mut open)
            .resizable(true)
            .default_width(480.0)
            .show(ctx, |ui| {
                ui.label("Built-in Languages (always available):");
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(self.active_code == "en", "English (EN)")
                        .clicked()
                    {
                        self.set_language("en");
                        *ocr_lang = "eng".to_string();
                    }
                    if ui
                        .selectable_label(self.active_code == "bn", "বাংলা (BN)")
                        .clicked()
                    {
                        self.set_language("bn");
                        *ocr_lang = "ben".to_string();
                    }
                });

                ui.separator();
                ui.label("Downloadable Language Packs (from GitHub):");
                ui.add_space(4.0);

                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        let entries = self.manifest.clone();
                        for entry in entries {
                            ui.horizontal(|ui| {
                                let label = if entry.rtl {
                                    format!("{} ({}) [RTL]", entry.name, entry.native_name)
                                } else {
                                    format!("{} ({})", entry.name, entry.native_name)
                                };
                                ui.label(label);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| match self
                                        .states
                                        .get(&entry.code)
                                        .cloned()
                                        .unwrap_or(DownloadState::Idle)
                                    {
                                        DownloadState::Idle => {
                                            if ui.button("Download").clicked() {
                                                self.start_download(entry.clone());
                                            }
                                        }
                                        DownloadState::Downloading { progress, label } => {
                                            ui.add(
                                                egui::ProgressBar::new(progress)
                                                    .desired_width(150.0)
                                                    .text(label),
                                            );
                                        }
                                        DownloadState::Installed => {
                                            let selected = self.active_code == entry.code;
                                            if ui
                                                .selectable_label(
                                                    selected,
                                                    if selected { "Active" } else { "Use" },
                                                )
                                                .clicked()
                                            {
                                                self.set_language(&entry.code);
                                                *ocr_lang =
                                                    Self::ocr_code(&entry.code).to_string();
                                            }
                                        }
                                        DownloadState::Error(err) => {
                                            if ui.button("Retry").on_hover_text(err).clicked() {
                                                self.start_download(entry.clone());
                                            }
                                        }
                                    },
                                );
                            });
                            ui.separator();
                        }
                    });

                ui.label(egui::RichText::new(&self.status).small().weak());
            });
        self.show_window = open;
    }

    fn builtin_english() -> HashMap<String, String> {
        let mut m = HashMap::new();
        m.insert("menu".into(), "Menu".into());
        m.insert("open_pdf".into(), "Open PDF...".into());
        m.insert("languages".into(), "Languages...".into());
        m.insert("offline_ocr".into(), "Offline OCR".into());
        m
    }

    fn builtin_bengali() -> HashMap<String, String> {
        let mut m = HashMap::new();
        m.insert("menu".into(), "মেনু".into());
        m.insert("open_pdf".into(), "PDF খুলুন...".into());
        m.insert("languages".into(), "ভাষা...".into());
        m.insert("offline_ocr".into(), "অফলাইন OCR".into());
        m
    }
}

fn download_file_curl(url: &str, dest: &Path) -> Result<(), String> {
    let status = std::process::Command::new("curl")
        .args(["-fsSL", url, "-o"])
        .arg(dest)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("curl exited with {status}"))
    }
}
