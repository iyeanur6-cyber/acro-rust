mod acro_share_ui;
mod enterprise;
mod i18n;
mod security;
mod sig_verify;
use eframe::egui;
use lopdf::{content::Operation, Document, Object, Stream};
use pdfium_render::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

#[derive(Clone, PartialEq)]
enum ToolMode {
    View,
    SelectText,
    GreenTick,
    PlaceSign,
    TextBox,
    Highlight,
    StickyNote,
    Redact,
    Freehand,
    ShapeRect,
    ShapeCircle,
    ShapeArrow,
}

#[derive(Clone)]
struct GreenTickStamp {
    nx: f32,
    ny: f32,
}

#[derive(Clone)]
struct SignStamp {
    nx: f32,
    ny: f32,
    strokes: Vec<Vec<(f32, f32)>>,
}

#[derive(Clone)]
struct TextStamp {
    nx: f32,
    ny: f32,
    text: String,
    font_size: f32,
}

#[derive(Clone)]
struct HighlightRect {
    nx1: f32,
    ny1: f32,
    nx2: f32,
    ny2: f32,
}

#[derive(Clone)]
struct StickyNoteStamp {
    nx: f32,
    ny: f32,
    note: String,
}

#[derive(Clone)]
struct FreehandStroke {
    points: Vec<(f32, f32)>,
}

#[derive(Clone)]
enum ShapeKind {
    Rect,
    Circle,
    Arrow,
}

#[derive(Clone)]
struct ShapeStamp {
    kind: ShapeKind,
    nx1: f32,
    ny1: f32,
    nx2: f32,
    ny2: f32,
}

#[derive(Clone)]
struct FormFieldEntry {
    name: String,
    value: String,
    is_checkbox: bool,
    checked: bool,
}

#[derive(Clone)]
enum UndoAction {
    Tick(usize),
    Sign(usize),
    Text(usize),
    Highlight(usize),
    Note(usize),
    Redact(usize),
    Freehand(usize),
    Shape(usize),
}

// Background Thumbnail Worker Messages
struct ThumbJob {
    tab_id: usize,
    page_idx: usize,
    pdf_path: PathBuf,
}

struct ThumbResult {
    tab_id: usize,
    page_idx: usize,
    size: [usize; 2],
    pixels: Vec<u8>,
}

struct PdfTab {
    id: usize,
    title: String,
    path: PathBuf,
    document: PdfDocument<'static>,
    current_page: usize,
    total_pages: usize,
    zoom: f32,
    page_textures: HashMap<usize, egui::TextureHandle>,
    page_sizes: Vec<(f32, f32)>,
    thumbnails: HashMap<usize, egui::TextureHandle>,
    requested_thumbs: HashSet<usize>,
    cached_zoom: f32,
    dark_invert_pages: bool,
    cached_invert: bool,

    ticks: HashMap<usize, Vec<GreenTickStamp>>,
    signs: HashMap<usize, Vec<SignStamp>>,
    texts: HashMap<usize, Vec<TextStamp>>,
    highlights: HashMap<usize, Vec<HighlightRect>>,
    notes: HashMap<usize, Vec<StickyNoteStamp>>,
    redactions: HashMap<usize, Vec<HighlightRect>>,
    freehands: HashMap<usize, Vec<FreehandStroke>>,
    shapes: HashMap<usize, Vec<ShapeStamp>>,
    undo_stack: Vec<UndoAction>,
    search_matches: Vec<usize>,
    search_cursor: usize,
    scroll_to_page: Option<usize>,
    selected_text_preview: String,
    sig_reports: Vec<sig_verify::SignatureReport>,
}

struct AcroApp {
    share: acro_share_ui::AcroShareState,
    pdfium: &'static Pdfium,
    tabs: Vec<PdfTab>,
    next_tab_id: usize,
    active_tab: usize,
    show_all_tools: bool,
    show_right_panel: bool,
    show_toc_tab: bool,
    is_dark_theme: bool,
    status: String,

    // Background Thumbnail Thread
    thumb_tx: Sender<ThumbJob>,
    thumb_rx: Receiver<ThumbResult>,

    // Drag-and-drop page reorder state
    dragged_page_idx: Option<usize>,

    tool: ToolMode,
    drag_start: Option<(usize, f32, f32)>,
    text_input: String,
    note_input: String,
    show_text_popup: bool,
    show_note_popup: bool,
    pending_pos: Option<(usize, f32, f32)>,

    show_split_popup: bool,
    split_from: String,
    split_to: String,

    show_password_popup: bool,
    password_input: String,
    password_mode_unlock: bool,

    show_search: bool,
    search_query: String,

    show_sign_pad: bool,
    pad_strokes: Vec<Vec<(f32, f32)>>,
    saved_signature: Vec<Vec<(f32, f32)>>,

    show_ocr_popup: bool,
    ocr_output: String,
    ocr_lang: String,
    i18n: i18n::LanguageManager,

    show_crypto_popup: bool,
    cert_password: String,
    crypto_status: String,

    show_diff_popup: bool,
    diff_report: String,
    diff_target_name: String,

    // v1.1 AcroForms & Print Dialog
    show_forms_popup: bool,
    form_fields: Vec<FormFieldEntry>,
    show_print_popup: bool,
    printers: Vec<String>,
    selected_printer: String,
    print_copies: String,
}

// Adobe Acrobat Color Palette
const ADOBE_RED: egui::Color32 = egui::Color32::from_rgb(220, 40, 40);
const ADOBE_BLUE: egui::Color32 = egui::Color32::from_rgb(20, 115, 230);

impl AcroApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::setup_bengali_fonts(&cc.egui_ctx);
        Self::apply_theme(&cc.egui_ctx, true);

        let bindings =
            Pdfium::bind_to_library(Pdfium::pdfium_platform_library_name_at_path("./libs/lib/"))
                .or_else(|_| Pdfium::bind_to_system_library())
                .expect("libpdfium.so paoa jayni! ./libs/lib/ folder check koro.");

        // Spawn dedicated background thread for non-blocking thumbnail rendering
        let (job_tx, job_rx) = channel::<ThumbJob>();
        let (res_tx, res_rx) = channel::<ThumbResult>();

        thread::spawn(move || {
            let worker_bindings = Pdfium::bind_to_library(
                Pdfium::pdfium_platform_library_name_at_path("./libs/lib/"),
            )
            .or_else(|_| Pdfium::bind_to_system_library());

            let Ok(b) = worker_bindings else { return };
            let worker_pdfium = Pdfium::new(b);
            let mut cached_path: Option<PathBuf> = None;
            let mut cached_doc: Option<PdfDocument<'_>> = None;

            while let Ok(job) = job_rx.recv() {
                if cached_path.as_ref() != Some(&job.pdf_path) {
                    cached_doc = worker_pdfium.load_pdf_from_file(&job.pdf_path, None).ok();
                    cached_path = Some(job.pdf_path.clone());
                }
                if let Some(doc) = &cached_doc {
                    if let Ok(page) = doc.pages().get(job.page_idx as u16) {
                        let config = PdfRenderConfig::new().set_target_width(110);
                        if let Ok(bitmap) = page.render_with_config(&config) {
                            let pixels = bitmap.as_image().into_rgba8().into_raw();
                            let size = [bitmap.width() as usize, bitmap.height() as usize];
                            let _ = res_tx.send(ThumbResult {
                                tab_id: job.tab_id,
                                page_idx: job.page_idx,
                                size,
                                pixels,
                            });
                        }
                    }
                }
            }
        });

        Self {
            share: {
                let home = std::path::PathBuf::from(
                    dirs::home_dir().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| ".".to_string()),
                );
                let host = std::env::var("HOSTNAME").unwrap_or_else(|_| "AcroRust-PC".to_string());
                acro_share_ui::AcroShareState::start(
                    dirs::data_local_dir().unwrap_or_else(|| home.join(".local/share")).join("acro-rust/share"),
                    dirs::download_dir().unwrap_or_else(|| home.join("Downloads")),
                    host,
                )
            },
            pdfium: Box::leak(Box::new(Pdfium::new(bindings))),
            tabs: Vec::new(),
            next_tab_id: 1,
            active_tab: 0,
            show_all_tools: true,
            show_right_panel: true,
            show_toc_tab: false,
            is_dark_theme: true,
            status: "Ready  •  AcroRust v1.0 Pro Engine".to_string(),
            thumb_tx: job_tx,
            thumb_rx: res_rx,
            dragged_page_idx: None,
            tool: ToolMode::View,
            drag_start: None,
            text_input: String::new(),
            note_input: String::new(),
            show_text_popup: false,
            show_note_popup: false,
            pending_pos: None,
            show_split_popup: false,
            split_from: "1".to_string(),
            split_to: "1".to_string(),
            show_password_popup: false,
            password_input: String::new(),
            password_mode_unlock: false,
            show_search: false,
            search_query: String::new(),
            show_sign_pad: false,
            pad_strokes: Vec::new(),
            saved_signature: Vec::new(),
            show_ocr_popup: false,
            ocr_output: String::new(),
            ocr_lang: "eng".to_string(),
            i18n: i18n::LanguageManager::new(),
            show_crypto_popup: false,
            cert_password: String::new(),
            crypto_status: String::new(),
            show_diff_popup: false,
            diff_report: String::new(),
            diff_target_name: String::new(),
            show_forms_popup: false,
            form_fields: Vec::new(),
            show_print_popup: false,
            printers: Vec::new(),
            selected_printer: String::new(),
            print_copies: "1".to_string(),
        }
    }

    /// Load system Bengali/Unicode font if available so Bengali text never shows '??'
    fn setup_bengali_fonts(ctx: &egui::Context) {
        let candidates = [
            "/usr/share/fonts/truetype/noto/NotoSansBengali-Regular.ttf",
            "/usr/share/fonts/truetype/lohit-bengali/Lohit-Bengali.ttf",
            "/usr/share/fonts/opentype/noto/NotoSansBengali-Regular.otf",
        ];
        for path in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                let mut fonts = egui::FontDefinitions::default();
                fonts
                    .font_data
                    .insert("bengali".to_owned(), egui::FontData::from_owned(bytes));
                if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                    list.push("bengali".to_owned());
                }
                if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                    list.push("bengali".to_owned());
                }
                ctx.set_fonts(fonts);
                break;
            }
        }
    }

    fn apply_theme(ctx: &egui::Context, dark: bool) {
        if dark {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = egui::Color32::from_rgb(42, 42, 42);
            visuals.window_fill = egui::Color32::from_rgb(38, 38, 38);
            visuals.override_text_color = Some(egui::Color32::from_rgb(235, 235, 235));
            visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(54, 54, 54);
            visuals.widgets.inactive.rounding = egui::Rounding::same(5.0);
            visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(72, 72, 72);
            visuals.widgets.hovered.rounding = egui::Rounding::same(5.0);
            visuals.widgets.active.bg_fill = ADOBE_BLUE;
            visuals.selection.bg_fill = ADOBE_BLUE;
            ctx.set_visuals(visuals);
        } else {
            let mut visuals = egui::Visuals::light();
            visuals.panel_fill = egui::Color32::from_rgb(245, 245, 245);
            visuals.window_fill = egui::Color32::from_rgb(252, 252, 252);
            visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(232, 232, 232);
            visuals.widgets.inactive.rounding = egui::Rounding::same(5.0);
            visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(215, 215, 215);
            visuals.widgets.hovered.rounding = egui::Rounding::same(5.0);
            visuals.widgets.active.bg_fill = ADOBE_BLUE;
            visuals.selection.bg_fill = ADOBE_BLUE;
            ctx.set_visuals(visuals);
        }
    }

    fn poll_thumbnails(&mut self, ctx: &egui::Context) {
        while let Ok(res) = self.thumb_rx.try_recv() {
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == res.tab_id) {
                let color_img = egui::ColorImage::from_rgba_unmultiplied(res.size, &res.pixels);
                let handle = ctx.load_texture(
                    format!("thumb_{}_{}", res.tab_id, res.page_idx),
                    color_img,
                    egui::TextureOptions::LINEAR,
                );
                tab.thumbnails.insert(res.page_idx, handle);
                ctx.request_repaint();
            }
        }
    }

    fn open_file_in_new_tab(&mut self, path: PathBuf) {
        let pdfium_ref: &'static Pdfium = self.pdfium;
        match pdfium_ref.load_pdf_from_file(&path, None) {
            Ok(doc) => {
                let total_pages = doc.pages().len() as usize;
                let mut page_sizes = Vec::with_capacity(total_pages);
                for i in 0..total_pages {
                    if let Ok(p) = doc.pages().get(i as u16) {
                        page_sizes.push((p.width().value, p.height().value));
                    } else {
                        page_sizes.push((595.0, 842.0));
                    }
                }
                let title = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Untitled.pdf".to_string());
                let id = self.next_tab_id;
                self.next_tab_id += 1;
                self.tabs.push(PdfTab {
                    id,
                    title: title.clone(),
                    path: path.clone(),
                    document: doc,
                    current_page: 0,
                    total_pages,
                    zoom: 1.25,
                    page_textures: HashMap::new(),
                    page_sizes,
                    thumbnails: HashMap::new(),
                    requested_thumbs: HashSet::new(),
                    cached_zoom: 1.25,
                    dark_invert_pages: false,
                    cached_invert: false,
                    ticks: HashMap::new(),
                    signs: HashMap::new(),
                    texts: HashMap::new(),
                    highlights: HashMap::new(),
                    notes: HashMap::new(),
                    redactions: HashMap::new(),
                    freehands: HashMap::new(),
                    shapes: HashMap::new(),
                    undo_stack: Vec::new(),
                    search_matches: Vec::new(),
                    search_cursor: 0,
                    scroll_to_page: None,
                    selected_text_preview: String::new(),
                    sig_reports: sig_verify::verify_pdf_signatures(&path, None).unwrap_or_default(),
                });
                self.active_tab = self.tabs.len() - 1;
                self.split_from = "1".to_string();
                self.split_to = total_pages.to_string();
                self.status = format!("Opened: {} ({} pages)", title, total_pages);
            }
            Err(e) => {
                self.status = format!("Error loading PDF: {:?}", e);
            }
        }
    }

    fn reload_active_tab(&mut self) {
        if let Some(tab) = self.tabs.get(self.active_tab) {
            let p = tab.path.clone();
            let keep_page = tab.current_page;
            let pdfium_ref: &'static Pdfium = self.pdfium;
            if let Ok(doc) = pdfium_ref.load_pdf_from_file(&p, None) {
                let total = doc.pages().len() as usize;
                let mut page_sizes = Vec::with_capacity(total);
                for i in 0..total {
                    if let Ok(pg) = doc.pages().get(i as u16) {
                        page_sizes.push((pg.width().value, pg.height().value));
                    } else {
                        page_sizes.push((595.0, 842.0));
                    }
                }
                if let Some(t) = self.tabs.get_mut(self.active_tab) {
                    t.document = doc;
                    t.total_pages = total;
                    t.page_sizes = page_sizes;
                    t.current_page = keep_page.min(total.saturating_sub(1));
                    t.page_textures.clear();
                    t.thumbnails.clear();
                    t.requested_thumbs.clear();
                }
            }
        }
    }

    /// Reorder pages permanently via drag-and-drop in the right sidebar
    fn reorder_pages(&mut self, from_idx: usize, to_idx: usize) {
        if from_idx == to_idx {
            return;
        }
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let src_path = tab.path.clone();
        let Ok(mut doc) = Document::load(&src_path) else {
            return;
        };

        let mut page_ids: Vec<lopdf::ObjectId> = doc.get_pages().into_values().collect();
        if from_idx >= page_ids.len() || to_idx >= page_ids.len() {
            return;
        }

        let moved = page_ids.remove(from_idx);
        page_ids.insert(to_idx, moved);

        if let Ok(pages_id) = doc
            .catalog()
            .and_then(|c| c.get(b"Pages"))
            .and_then(|p| p.as_reference())
        {
            if let Ok(pages_dict) = doc.get_dictionary_mut(pages_id) {
                pages_dict.set(
                    "Kids",
                    page_ids
                        .iter()
                        .map(|&id| Object::Reference(id))
                        .collect::<Vec<_>>(),
                );
            }
        }

        if doc.save(&src_path).is_ok() {
            self.status = format!("Moved Page {} -> Page {}", from_idx + 1, to_idx + 1);
            self.reload_active_tab();
        }
    }

    fn extract_text_in_rect(
        tab: &PdfTab,
        page_idx: usize,
        nx1: f32,
        ny1: f32,
        nx2: f32,
        ny2: f32,
    ) -> String {
        let Ok(page) = tab.document.pages().get(page_idx as u16) else {
            return String::new();
        };
        let Ok(text) = page.text() else {
            return String::new();
        };
        let pw = page.width().value;
        let ph = page.height().value;
        let left = PdfPoints::new(nx1.min(nx2) * pw);
        let right = PdfPoints::new(nx1.max(nx2) * pw);
        let top = PdfPoints::new((1.0 - ny1.min(ny2)) * ph);
        let bottom = PdfPoints::new((1.0 - ny1.max(ny2)) * ph);
        let rect = PdfRect::new(bottom, left, top, right);
        text.inside_rect(rect)
    }

    fn ensure_page_rendered(tab: &mut PdfTab, page_idx: usize, ctx: &egui::Context) {
        if tab.cached_zoom != tab.zoom || tab.cached_invert != tab.dark_invert_pages {
            tab.page_textures.clear();
            tab.cached_zoom = tab.zoom;
            tab.cached_invert = tab.dark_invert_pages;
        }
        if tab.page_textures.contains_key(&page_idx) {
            return;
        }
        if let Ok(page) = tab.document.pages().get(page_idx as u16) {
            let width = (page.width().value * tab.zoom) as i32;
            let config = PdfRenderConfig::new().set_target_width(width.max(100));
            if let Ok(bitmap) = page.render_with_config(&config) {
                let mut pixels = bitmap.as_image().into_rgba8().into_raw();
                if tab.dark_invert_pages {
                    for chunk in pixels.chunks_exact_mut(4) {
                        chunk[0] = 255 - chunk[0];
                        chunk[1] = 255 - chunk[1];
                        chunk[2] = 255 - chunk[2];
                    }
                }
                let size = [bitmap.width() as usize, bitmap.height() as usize];
                let color_img = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
                let handle = ctx.load_texture(
                    format!("page_{}_{}", tab.id, page_idx),
                    color_img,
                    egui::TextureOptions::LINEAR,
                );
                tab.page_textures.insert(page_idx, handle);
            }
        }
    }

    fn undo_last(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        if let Some(action) = tab.undo_stack.pop() {
            match action {
                UndoAction::Tick(p) => {
                    if let Some(v) = tab.ticks.get_mut(&p) {
                        v.pop();
                    }
                }
                UndoAction::Sign(p) => {
                    if let Some(v) = tab.signs.get_mut(&p) {
                        v.pop();
                    }
                }
                UndoAction::Text(p) => {
                    if let Some(v) = tab.texts.get_mut(&p) {
                        v.pop();
                    }
                }
                UndoAction::Highlight(p) => {
                    if let Some(v) = tab.highlights.get_mut(&p) {
                        v.pop();
                    }
                }
                UndoAction::Note(p) => {
                    if let Some(v) = tab.notes.get_mut(&p) {
                        v.pop();
                    }
                }
                UndoAction::Redact(p) => {
                    if let Some(v) = tab.redactions.get_mut(&p) {
                        v.pop();
                    }
                }
                UndoAction::Freehand(p) => {
                    if let Some(v) = tab.freehands.get_mut(&p) {
                        v.pop();
                    }
                }
                UndoAction::Shape(p) => {
                    if let Some(v) = tab.shapes.get_mut(&p) {
                        v.pop();
                    }
                }
            }
            self.status = "Undid last action.".to_string();
        } else {
            self.status = "Nothing to undo.".to_string();
        }
    }

    fn run_search(&mut self) {
        let query = self.search_query.trim().to_lowercase();
        let Some(tab) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        tab.search_matches.clear();
        tab.search_cursor = 0;
        if query.is_empty() {
            return;
        }
        for idx in 0..tab.total_pages {
            if let Ok(page) = tab.document.pages().get(idx as u16) {
                if let Ok(text) = page.text() {
                    if text.all().to_lowercase().contains(&query) {
                        tab.search_matches.push(idx);
                    }
                }
            }
        }
        if let Some(&first_page) = tab.search_matches.first() {
            tab.current_page = first_page;
            self.status = format!(
                "Found '{}' on {} page(s).",
                self.search_query,
                tab.search_matches.len()
            );
        } else {
            self.status = format!("No matches found for '{}'.", self.search_query);
        }
    }

    fn get_page_size(doc: &Document, page_id: lopdf::ObjectId) -> Option<(f32, f32)> {
        let dict = doc.get_dictionary(page_id).ok()?;
        let media_box = dict.get(b"MediaBox").ok()?.as_array().ok()?;
        if media_box.len() == 4 {
            let x1 = media_box[0].as_f32().unwrap_or(0.0);
            let y1 = media_box[1].as_f32().unwrap_or(0.0);
            let x2 = media_box[2].as_f32().unwrap_or(595.0);
            let y2 = media_box[3].as_f32().unwrap_or(842.0);
            return Some(((x2 - x1).abs(), (y2 - y1).abs()));
        }
        None
    }

    fn save_pdf_with_overlays(&mut self, out_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Ok(mut doc) = Document::load(&tab.path) else {
            self.status = "PDF load failed!".to_string();
            return;
        };
        let pages: Vec<(u32, lopdf::ObjectId)> = doc.get_pages().into_iter().collect();
        for (page_num, page_id) in pages {
            let idx = (page_num as usize).saturating_sub(1);
            let has_any = tab.ticks.contains_key(&idx)
                || tab.signs.contains_key(&idx)
                || tab.texts.contains_key(&idx)
                || tab.highlights.contains_key(&idx);
            if !has_any {
                continue;
            }
            let (pw, ph) = Self::get_page_size(&doc, page_id).unwrap_or((595.0, 842.0));
            let mut ops: Vec<Operation> = Vec::new();
            if let Some(list) = tab.highlights.get(&idx) {
                for h in list {
                    let x = h.nx1.min(h.nx2) * pw;
                    let w = (h.nx2 - h.nx1).abs() * pw;
                    let y_bot = (1.0 - h.ny1.max(h.ny2)) * ph;
                    let ht = (h.ny2 - h.ny1).abs() * ph;
                    ops.push(Operation::new("q", vec![]));
                    ops.push(Operation::new(
                        "rg",
                        vec![1.0.into(), 0.95.into(), 0.25.into()],
                    ));
                    ops.push(Operation::new(
                        "re",
                        vec![x.into(), y_bot.into(), w.into(), ht.into()],
                    ));
                    ops.push(Operation::new("f", vec![]));
                    ops.push(Operation::new("Q", vec![]));
                }
            }
            if let Some(list) = tab.ticks.get(&idx) {
                for t in list {
                    let cx = t.nx * pw;
                    let cy = (1.0 - t.ny) * ph;
                    let s = 14.0;
                    ops.push(Operation::new("q", vec![]));
                    ops.push(Operation::new(
                        "RG",
                        vec![0.0.into(), 0.65.into(), 0.15.into()],
                    ));
                    ops.push(Operation::new("w", vec![3.2.into()]));
                    ops.push(Operation::new("m", vec![(cx - s * 0.5).into(), cy.into()]));
                    ops.push(Operation::new(
                        "l",
                        vec![(cx - s * 0.1).into(), (cy - s * 0.45).into()],
                    ));
                    ops.push(Operation::new(
                        "l",
                        vec![(cx + s * 0.65).into(), (cy + s * 0.55).into()],
                    ));
                    ops.push(Operation::new("S", vec![]));
                    ops.push(Operation::new("Q", vec![]));
                }
            }
            if let Some(list) = tab.signs.get(&idx) {
                for sig in list {
                    let box_w = 120.0;
                    let box_h = 45.0;
                    let ox = sig.nx * pw - box_w * 0.5;
                    let oy = (1.0 - sig.ny) * ph - box_h * 0.5;
                    ops.push(Operation::new("q", vec![]));
                    ops.push(Operation::new(
                        "RG",
                        vec![0.05.into(), 0.1.into(), 0.55.into()],
                    ));
                    ops.push(Operation::new("w", vec![1.8.into()]));
                    for stroke in &sig.strokes {
                        if let Some((fx, fy)) = stroke.first() {
                            ops.push(Operation::new(
                                "m",
                                vec![(ox + fx * box_w).into(), (oy + (1.0 - fy) * box_h).into()],
                            ));
                            for (px, py) in stroke.iter().skip(1) {
                                ops.push(Operation::new(
                                    "l",
                                    vec![
                                        (ox + px * box_w).into(),
                                        (oy + (1.0 - py) * box_h).into(),
                                    ],
                                ));
                            }
                            ops.push(Operation::new("S", vec![]));
                        }
                    }
                    ops.push(Operation::new("Q", vec![]));
                }
            }
            if let Some(list) = tab.texts.get(&idx) {
                for tx in list {
                    ops.push(Operation::new("q", vec![]));
                    ops.push(Operation::new("BT", vec![]));
                    ops.push(Operation::new(
                        "rg",
                        vec![0.0.into(), 0.0.into(), 0.0.into()],
                    ));
                    ops.push(Operation::new(
                        "Tf",
                        vec!["Helvetica".into(), tx.font_size.into()],
                    ));
                    ops.push(Operation::new(
                        "Td",
                        vec![(tx.nx * pw).into(), ((1.0 - tx.ny) * ph).into()],
                    ));
                    ops.push(Operation::new(
                        "Tj",
                        vec![Object::string_literal(tx.text.as_bytes())],
                    ));
                    ops.push(Operation::new("ET", vec![]));
                    ops.push(Operation::new("Q", vec![]));
                }
            }
            let content = lopdf::content::Content { operations: ops };
            let _ = doc.add_to_page_content(page_id, content);

            let freehands: Vec<Vec<(f32, f32)>> = tab
                .freehands
                .get(&idx)
                .map(|v| v.iter().map(|s| s.points.clone()).collect())
                .unwrap_or_default();
            let mut rects = Vec::new();
            let mut circles = Vec::new();
            let mut arrows = Vec::new();
            if let Some(shs) = tab.shapes.get(&idx) {
                for sh in shs {
                    match sh.kind {
                        ShapeKind::Rect => rects.push((sh.nx1, sh.ny1, sh.nx2, sh.ny2)),
                        ShapeKind::Circle => circles.push((sh.nx1, sh.ny1, sh.nx2, sh.ny2)),
                        ShapeKind::Arrow => arrows.push((sh.nx1, sh.ny1, sh.nx2, sh.ny2)),
                    }
                }
            }
            enterprise::write_shapes_to_pdf_stream(
                &mut doc, page_id, pw, ph, &freehands, &rects, &circles, &arrows,
            );
        }
        if doc.save(&out_path).is_ok() {
            self.status = format!("Saved: {:?}", out_path.file_name().unwrap_or_default());
            self.open_file_in_new_tab(out_path);
        } else {
            self.status = "Save failed!".to_string();
        }
    }

    fn apply_permanent_redaction(&mut self, out_path: PathBuf) {
        use lopdf::Dictionary;
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        if tab.redactions.is_empty() {
            self.status = "No redaction boxes marked!".to_string();
            return;
        }
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let mut page_ids = Vec::new();
        for idx in 0..tab.total_pages {
            let Ok(page) = tab.document.pages().get(idx as u16) else {
                self.status = format!("Redaction aborted: failed to load page {}.", idx + 1);
                return;
            };
            let pw = page.width().value;
            let ph = page.height().value;
            let config = PdfRenderConfig::new().set_target_width(((pw * 2.5) as i32).max(1200));
            let Ok(bitmap) = page.render_with_config(&config) else {
                self.status = format!("Redaction aborted: failed to render page {}.", idx + 1);
                return;
            };
            let mut img = bitmap.as_image().to_rgb8();
            let (w, h) = img.dimensions();
            if let Some(boxes) = tab.redactions.get(&idx) {
                for b in boxes {
                    let x1 = (b.nx1.min(b.nx2) * w as f32).clamp(0.0, (w - 1) as f32) as u32;
                    let x2 = (b.nx1.max(b.nx2) * w as f32).clamp(0.0, (w - 1) as f32) as u32;
                    let y1 = (b.ny1.min(b.ny2) * h as f32).clamp(0.0, (h - 1) as f32) as u32;
                    let y2 = (b.ny1.max(b.ny2) * h as f32).clamp(0.0, (h - 1) as f32) as u32;
                    for y in y1..=y2 {
                        for x in x1..=x2 {
                            img.put_pixel(x, y, image::Rgb([0, 0, 0]));
                        }
                    }
                }
            }
            let mut img_dict = Dictionary::new();
            img_dict.set("Type", "XObject");
            img_dict.set("Subtype", "Image");
            img_dict.set("Width", w as i64);
            img_dict.set("Height", h as i64);
            img_dict.set("ColorSpace", "DeviceRGB");
            img_dict.set("BitsPerComponent", 8);
            let img_id = doc.add_object(Stream::new(img_dict, img.into_raw()));
            let ops = lopdf::content::Content {
                operations: vec![
                    Operation::new("q", vec![]),
                    Operation::new(
                        "cm",
                        vec![pw.into(), 0.into(), 0.into(), ph.into(), 0.into(), 0.into()],
                    ),
                    Operation::new("Do", vec!["Im0".into()]),
                    Operation::new("Q", vec![]),
                ],
            };
            let content_id = doc.add_object(Stream::new(
                Dictionary::new(),
                ops.encode().unwrap_or_default(),
            ));
            let mut xobj = Dictionary::new();
            xobj.set("Im0", img_id);
            let mut resources = Dictionary::new();
            resources.set("XObject", xobj);
            let mut page_dict = Dictionary::new();
            page_dict.set("Type", "Page");
            page_dict.set("Parent", pages_id);
            page_dict.set("MediaBox", vec![0.into(), 0.into(), pw.into(), ph.into()]);
            page_dict.set("Resources", resources);
            page_dict.set("Contents", content_id);
            page_ids.push(doc.add_object(page_dict));
        }
        let mut pages_dict = Dictionary::new();
        pages_dict.set("Type", "Pages");
        pages_dict.set(
            "Kids",
            page_ids
                .iter()
                .map(|&id| Object::Reference(id))
                .collect::<Vec<_>>(),
        );
        pages_dict.set("Count", page_ids.len() as i64);
        doc.objects.insert(pages_id, Object::Dictionary(pages_dict));
        let catalog_id =
            doc.add_object(lopdf::dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog_id);
        if doc.save(&out_path).is_ok() {
            self.status = "Permanent Redaction applied!".to_string();
            self.open_file_in_new_tab(out_path);
        }
    }

    fn run_ocr_on_current_page(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Ok(page) = tab.document.pages().get(tab.current_page as u16) else {
            return;
        };
        let config =
            PdfRenderConfig::new().set_target_width(((page.width().value * 2.5) as i32).max(1400));
        let Ok(bitmap) = page.render_with_config(&config) else {
            return;
        };
        let Ok(_tmp_ocr_guard) = tempfile::Builder::new().suffix(".png").tempfile() else {
            self.status = "OCR aborted: temp file failed.".to_string();
            return;
        };
        let tmp_img = _tmp_ocr_guard.path().to_path_buf();
        if bitmap.as_image().into_rgba8().save(&tmp_img).is_err() {
            return;
        }
        let output = Command::new("tesseract")
            .arg(&tmp_img)
            .arg("stdout")
            .args({
                let td = i18n::LanguageManager::langs_dir().join("tessdata");
                if td.join(format!("{}.traineddata", self.ocr_lang)).exists() {
                    vec!["--tessdata-dir".to_string(), td.to_string_lossy().to_string(), "-l".to_string(), self.ocr_lang.clone()]
                } else {
                    vec!["-l".to_string(), self.ocr_lang.clone()]
                }
            })
            .output();
        let _ = std::fs::remove_file(&tmp_img);
        match output {
            Ok(out) if out.status.success() => {
                self.ocr_output = String::from_utf8_lossy(&out.stdout).to_string();
                self.show_ocr_popup = true;
                self.status = format!("OCR Done! ({} chars)", self.ocr_output.len());
            }
            _ => self.status = "Tesseract OCR failed!".to_string(),
        }
    }

    fn make_searchable_pdf(&mut self, out_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Ok(_tmp_search_guard) = tempfile::tempdir() else {
            self.status = "Searchable PDF aborted: temp dir failed.".to_string();
            return;
        };
        let tmp_dir = _tmp_search_guard.path().to_path_buf();
        let _ = std::fs::remove_dir_all(&tmp_dir);
        if std::fs::create_dir_all(&tmp_dir).is_err() {
            return;
        }
        let mut page_pdfs = Vec::new();
        for idx in 0..tab.total_pages {
            let Ok(page) = tab.document.pages().get(idx as u16) else {
                self.status = format!("Searchable PDF aborted: failed to load page {}.", idx + 1);
                return;
            };
            let config = PdfRenderConfig::new()
                .set_target_width(((page.width().value * 2.5) as i32).max(1400));
            let Ok(bitmap) = page.render_with_config(&config) else {
                self.status = format!("Searchable PDF aborted: failed to render page {}.", idx + 1);
                return;
            };
            let img_path = tmp_dir.join(format!("p_{}.png", idx));
            let base_out = tmp_dir.join(format!("p_{}_ocr", idx));
            let pdf_out = tmp_dir.join(format!("p_{}_ocr.pdf", idx));
            if bitmap.as_image().into_rgba8().save(&img_path).is_err() {
                self.status = format!("Searchable PDF aborted: failed to save page {}.", idx + 1);
                return;
            }
            let st = Command::new("tesseract")
                .arg(&img_path)
                .arg(&base_out)
                .args(["-l", &self.ocr_lang, "pdf"])
                .status();
            if matches!(st, Ok(s) if s.success()) && pdf_out.exists() {
                page_pdfs.push(pdf_out);
            }
        }
        if page_pdfs.len() != tab.total_pages {
            self.status = format!(
                "Searchable PDF aborted: only {}/{} pages succeeded.",
                page_pdfs.len(),
                tab.total_pages
            );
            return;
        }
        let mut cmd = Command::new("qpdf");
        cmd.args(["--empty", "--pages"]);
        for p in &page_pdfs {
            cmd.arg(p);
        }
        cmd.arg("--").arg(&out_path);
        let merged = cmd.status();
        let _ = std::fs::remove_dir_all(&tmp_dir);
        if merged.map(|s| s.success()).unwrap_or(false) {
            self.status = "Searchable PDF created!".to_string();
            self.open_file_in_new_tab(out_path);
        }
    }

    fn compare_with_pdf(&mut self, other_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let pdfium_ref = self.pdfium;
        let Ok(other_doc) = pdfium_ref.load_pdf_from_file(&other_path, None) else {
            return;
        };
        self.diff_target_name = other_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let max_pages = tab.total_pages.max(other_doc.pages().len() as usize);
        let mut report = String::new();
        for idx in 0..max_pages {
            let t1 = match tab.document.pages().get(idx as u16) {
                Ok(p) => p.text().map(|t| t.all()).unwrap_or_default(),
                Err(_) => String::new(),
            };
            let t2 = match other_doc.pages().get(idx as u16) {
                Ok(p) => p.text().map(|t| t.all()).unwrap_or_default(),
                Err(_) => String::new(),
            };
            let l1: Vec<&str> = t1
                .lines()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            let l2: Vec<&str> = t2
                .lines()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            if l1 != l2 {
                report.push_str(&format!("=== Page {} ===\n", idx + 1));
                for l in &l1 {
                    if !l2.contains(l) {
                        report.push_str(&format!("- [OLD] {}\n", l));
                    }
                }
                for l in &l2 {
                    if !l1.contains(l) {
                        report.push_str(&format!("+ [NEW] {}\n", l));
                    }
                }
                report.push('\n');
            }
        }
        if report.is_empty() {
            report = "Identical text across all pages!".to_string();
        }
        self.diff_report = report;
        self.show_diff_popup = true;
    }

    fn export_to_docx(&mut self, out_dir: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let st = Command::new("soffice")
            .args(["--headless", "--convert-to", "docx", "--outdir"])
            .arg(&out_dir)
            .arg(&tab.path)
            .status();
        self.status = if matches!(st, Ok(s) if s.success()) {
            "Exported .docx!".to_string()
        } else {
            "LibreOffice failed.".to_string()
        };
    }

    fn add_page_numbers_footer(&mut self, out_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Ok(mut doc) = Document::load(&tab.path) else {
            return;
        };
        let pages: Vec<(u32, lopdf::ObjectId)> = doc.get_pages().into_iter().collect();
        let total = pages.len();
        for (page_num, page_id) in pages {
            let (pw, _) = Self::get_page_size(&doc, page_id).unwrap_or((595.0, 842.0));
            let ops = vec![
                Operation::new("q", vec![]),
                Operation::new("BT", vec![]),
                Operation::new("rg", vec![0.35.into(), 0.35.into(), 0.35.into()]),
                Operation::new("Tf", vec!["Helvetica".into(), 10.0.into()]),
                Operation::new("Td", vec![(pw * 0.43).into(), 22.0.into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(
                        format!("Page {} of {}", page_num, total).as_bytes(),
                    )],
                ),
                Operation::new("ET", vec![]),
                Operation::new("Q", vec![]),
            ];
            let _ = doc.add_to_page_content(page_id, lopdf::content::Content { operations: ops });
        }
        if doc.save(&out_path).is_ok() {
            self.open_file_in_new_tab(out_path);
        }
    }

    fn apply_watermark_all_pages(&mut self, text: &str, out_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Ok(mut doc) = Document::load(&tab.path) else {
            return;
        };
        for (_, page_id) in doc.get_pages() {
            let (pw, ph) = Self::get_page_size(&doc, page_id).unwrap_or((595.0, 842.0));
            let c = 0.707_f32;
            let ops = vec![
                Operation::new("q", vec![]),
                Operation::new("BT", vec![]),
                Operation::new("rg", vec![0.75.into(), 0.75.into(), 0.75.into()]),
                Operation::new("Tf", vec!["Helvetica-Bold".into(), 48.0.into()]),
                Operation::new(
                    "Tm",
                    vec![
                        c.into(),
                        c.into(),
                        (-c).into(),
                        c.into(),
                        (pw * 0.2).into(),
                        (ph * 0.35).into(),
                    ],
                ),
                Operation::new("Tj", vec![Object::string_literal(text.as_bytes())]),
                Operation::new("ET", vec![]),
                Operation::new("Q", vec![]),
            ];
            let _ = doc.add_to_page_content(page_id, lopdf::content::Content { operations: ops });
        }
        if doc.save(&out_path).is_ok() {
            self.open_file_in_new_tab(out_path);
        }
    }

    fn encrypt_or_unlock_pdf(&mut self, password: &str, unlock: bool, out_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let st = if unlock {
            security::qpdf_decrypt(&tab.path, &out_path, password)
        } else {
            security::qpdf_encrypt_aes256(&tab.path, &out_path, password)
        };
        self.status = if st.is_ok() {
            if unlock {
                "Unlocked!"
            } else {
                "Encrypted (AES-256)!"
            }
            .to_string()
        } else {
            "qpdf failed!".to_string()
        };
    }

    fn compress_pdf(&mut self, out_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let st = Command::new("gs")
            .args([
                "-sDEVICE=pdfwrite",
                "-dCompatibilityLevel=1.4",
                "-dPDFSETTINGS=/ebook",
                "-dNOPAUSE",
                "-dQUIET",
                "-dBATCH",
            ])
            .arg(format!("-sOutputFile={}", out_path.to_string_lossy()))
            .arg(&tab.path)
            .status();
        if matches!(st, Ok(s) if s.success()) {
            self.open_file_in_new_tab(out_path);
        }
    }

    fn export_current_page_as_png(&mut self, out_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        if let Ok(page) = tab.document.pages().get(tab.current_page as u16) {
            let config = PdfRenderConfig::new()
                .set_target_width(((page.width().value * 2.5) as i32).max(800));
            if let Ok(bitmap) = page.render_with_config(&config) {
                if bitmap.as_image().into_rgba8().save(&out_path).is_ok() {
                    self.status = "Exported PNG!".to_string();
                }
            }
        }
    }

    fn images_to_pdf(&mut self, img_paths: Vec<PathBuf>, out_path: PathBuf) {
        use lopdf::Dictionary;
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let mut page_ids = Vec::new();
        for path in img_paths {
            let Ok(img) = image::open(&path) else {
                continue;
            };
            let rgb = img.to_rgb8();
            let (w, h) = rgb.dimensions();
            let mut d = Dictionary::new();
            d.set("Type", "XObject");
            d.set("Subtype", "Image");
            d.set("Width", w as i64);
            d.set("Height", h as i64);
            d.set("ColorSpace", "DeviceRGB");
            d.set("BitsPerComponent", 8);
            let img_id = doc.add_object(Stream::new(d, rgb.into_raw()));
            let pw = 595.0_f32;
            let ph = (h as f32 / w as f32) * pw;
            let ops = lopdf::content::Content {
                operations: vec![
                    Operation::new("q", vec![]),
                    Operation::new(
                        "cm",
                        vec![pw.into(), 0.into(), 0.into(), ph.into(), 0.into(), 0.into()],
                    ),
                    Operation::new("Do", vec!["Im0".into()]),
                    Operation::new("Q", vec![]),
                ],
            };
            let cid = doc.add_object(Stream::new(
                Dictionary::new(),
                ops.encode().unwrap_or_default(),
            ));
            let mut xobj = Dictionary::new();
            xobj.set("Im0", img_id);
            let mut res = Dictionary::new();
            res.set("XObject", xobj);
            let mut pd = Dictionary::new();
            pd.set("Type", "Page");
            pd.set("Parent", pages_id);
            pd.set("MediaBox", vec![0.into(), 0.into(), pw.into(), ph.into()]);
            pd.set("Resources", res);
            pd.set("Contents", cid);
            page_ids.push(doc.add_object(pd));
        }
        if page_ids.is_empty() {
            return;
        }
        let mut psd = Dictionary::new();
        psd.set("Type", "Pages");
        psd.set(
            "Kids",
            page_ids
                .iter()
                .map(|&id| Object::Reference(id))
                .collect::<Vec<_>>(),
        );
        psd.set("Count", page_ids.len() as i64);
        doc.objects.insert(pages_id, Object::Dictionary(psd));
        let cat = doc.add_object(lopdf::dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", cat);
        if doc.save(&out_path).is_ok() {
            self.open_file_in_new_tab(out_path);
        }
    }

    fn split_pdf(&mut self, from_page: u32, to_page: u32, out_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Ok(mut doc) = Document::load(&tab.path) else {
            return;
        };
        let total = doc.get_pages().len() as u32;
        let s = from_page.clamp(1, total);
        let e = to_page.clamp(s, total);
        doc.delete_pages(&(1..=total).filter(|&p| p < s || p > e).collect::<Vec<_>>());
        if doc.save(&out_path).is_ok() {
            self.status = format!("Extracted {}-{}", s, e);
        }
    }

    fn rotate_current_page(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let p = tab.path.clone();
        let target = (tab.current_page + 1) as u32;
        let Ok(mut doc) = Document::load(&p) else {
            return;
        };
        if let Some(&pid) = doc.get_pages().get(&target) {
            if let Ok(d) = doc.get_dictionary_mut(pid) {
                let r = d.get(b"Rotate").and_then(|o| o.as_i64()).unwrap_or(0);
                d.set("Rotate", Object::Integer((r + 90) % 360));
            }
            if doc.save(&p).is_ok() {
                self.reload_active_tab();
            }
        }
    }

    fn delete_current_page(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        if tab.total_pages <= 1 {
            return;
        }
        let p = tab.path.clone();
        let target = (tab.current_page + 1) as u32;
        let Ok(mut doc) = Document::load(&p) else {
            return;
        };
        doc.delete_pages(&[target]);
        if doc.save(&p).is_ok() {
            self.reload_active_tab();
        }
    }

    fn merge_pdf(&mut self, other_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let p = tab.path.clone();
        let Ok(mut d1) = Document::load(&p) else {
            return;
        };
        let Ok(mut d2) = Document::load(&other_path) else {
            return;
        };
        let mut max_id = d1.max_id;
        d2.renumber_objects_with(max_id + 1);
        max_id = d2.max_id;
        let add: Vec<lopdf::ObjectId> = d2.get_pages().into_values().collect();
        for (id, obj) in d2.objects {
            d1.objects.insert(id, obj);
        }
        d1.max_id = max_id;
        if let Ok(pid) = d1
            .catalog()
            .and_then(|c| c.get(b"Pages"))
            .and_then(|x| x.as_reference())
        {
            if let Ok(pd) = d1.get_dictionary_mut(pid) {
                if let Ok(kids) = pd.get_mut(b"Kids").and_then(|k| k.as_array_mut()) {
                    for id in &add {
                        kids.push(Object::Reference(*id));
                    }
                    let cnt = kids.len() as i64;
                    pd.set("Count", Object::Integer(cnt));
                }
            }
            for id in &add {
                if let Ok(pd) = d1.get_dictionary_mut(*id) {
                    pd.set("Parent", Object::Reference(pid));
                }
            }
        }
        if d1.save(&p).is_ok() {
            self.reload_active_tab();
        }
    }

    fn generate_self_signed_cert(&mut self, password: &str, out_dir: PathBuf) {
        let k = out_dir.join("signer_key.pem");
        let c = out_dir.join("signer_cert.pem");
        let pfx = out_dir.join("signer_id.p12");
        if security::generate_digital_id(&k, &c, &pfx, "AcroRust", password).is_ok() {
            self.crypto_status = "Created X.509 certificate + .p12!".to_string();
        }
    }

    fn sign_pdf_with_x509(&mut self, key: PathBuf, cert: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let sig = tab.path.with_extension("pdf.p7s");
        let sign_res =
            security::openssl_sign_cms(&tab.path, &cert, &key, &sig, &self.cert_password);
        self.crypto_status = match sign_res {
            Ok(_) => format!("Signed: {:?}", sig.file_name().unwrap_or_default()),
            Err(e) => e,
        };
    }

    fn verify_pdf_signature(&mut self, sig: PathBuf, cert: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let st = Command::new("openssl")
            .args([
                "cms",
                "-verify",
                "-binary",
                "-in",
                &sig.to_string_lossy(),
                "-inform",
                "DER",
                "-content",
                &tab.path.to_string_lossy(),
                "-CAfile",
                &cert.to_string_lossy(),
                "-out",
                "/dev/null",
            ])
            .status();
        self.crypto_status = if matches!(st, Ok(s) if s.success()) {
            "VALID SIGNATURE!".to_string()
        } else {
            "INVALID / TAMPERED!".to_string()
        };
    }

    /// 1. Interactive Fillable Forms (AcroForms): Scan & Load fields
    fn load_form_fields(&mut self) {
        self.form_fields.clear();
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Ok(doc) = Document::load(&tab.path) else {
            self.status = "Failed to load PDF for form inspection.".to_string();
            return;
        };

        for (_, obj) in &doc.objects {
            if let Ok(dict) = obj.as_dict() {
                if let Ok(t_obj) = dict.get(b"T") {
                    let name = match t_obj {
                        Object::String(bytes, _) => String::from_utf8_lossy(bytes).to_string(),
                        _ => continue,
                    };
                    let ft = dict.get(b"FT").and_then(|o| o.as_name()).unwrap_or(b"");
                    let is_checkbox = ft == b"Btn";
                    let val = dict
                        .get(b"V")
                        .map(|v| match v {
                            Object::String(bytes, _) => String::from_utf8_lossy(bytes).to_string(),
                            Object::Name(n) => String::from_utf8_lossy(n).to_string(),
                            _ => String::new(),
                        })
                        .unwrap_or_default();
                    let checked = is_checkbox && (val == "Yes" || val == "On" || val == "1");
                    self.form_fields.push(FormFieldEntry {
                        name,
                        value: val,
                        is_checkbox,
                        checked,
                    });
                }
            }
        }
        self.show_forms_popup = true;
        self.status = format!("Found {} fillable form field(s).", self.form_fields.len());
    }

    /// Save filled AcroForm fields back into PDF with /NeedAppearances true
    fn save_filled_form(&mut self, out_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Ok(mut doc) = Document::load(&tab.path) else {
            return;
        };

        let lookup: HashMap<String, &FormFieldEntry> = self
            .form_fields
            .iter()
            .map(|f| (f.name.clone(), f))
            .collect();

        for (_, obj) in doc.objects.iter_mut() {
            if let Ok(dict) = obj.as_dict_mut() {
                let name = match dict.get(b"T") {
                    Ok(Object::String(bytes, _)) => String::from_utf8_lossy(bytes).to_string(),
                    _ => continue,
                };
                if let Some(entry) = lookup.get(&name) {
                    if entry.is_checkbox {
                        let v = if entry.checked {
                            b"Yes".to_vec()
                        } else {
                            b"Off".to_vec()
                        };
                        dict.set("V", Object::Name(v.clone()));
                        dict.set("AS", Object::Name(v));
                    } else {
                        dict.set("V", Object::string_literal(entry.value.as_bytes()));
                    }
                }
            }
        }

        // Ensure Adobe/Chrome/Firefox render updated field values
        if let Ok(acro_id) = doc
            .catalog()
            .and_then(|c| c.get(b"AcroForm"))
            .and_then(|a| a.as_reference())
        {
            if let Ok(acro_dict) = doc.get_dictionary_mut(acro_id) {
                acro_dict.set("NeedAppearances", Object::Boolean(true));
            }
        }

        if doc.save(&out_path).is_ok() {
            self.status = format!(
                "Saved filled form: {:?}",
                out_path.file_name().unwrap_or_default()
            );
            self.open_file_in_new_tab(out_path);
            self.show_forms_popup = false;
        } else {
            self.status = "Failed to save filled form!".to_string();
        }
    }

    /// 2. Native Embedded PAdES Signature (/ByteRange + /Contents PKCS#7 hex injection)
    fn embed_pades_signature(&mut self, key_path: PathBuf, cert_path: PathBuf, out_path: PathBuf) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let Ok(mut raw) = std::fs::read(&tab.path) else {
            self.crypto_status = "Failed to read PDF bytes.".to_string();
            return;
        };

        // Reserve 32,768 hex chars (16,384 bytes) for PKCS#7 DER signature
        const SIG_HEX_LEN: usize = 32768;
        let placeholder_hex = "0".repeat(SIG_HEX_LEN);
        let sig_marker = format!("/Contents <{}>", placeholder_hex);
        let br_placeholder = "/ByteRange [0000000000 0000000000 0000000000 0000000000]";

        // Find previous startxref offset and pick a non-colliding object ID
        let prev_xref = String::from_utf8_lossy(&raw)
            .rfind("startxref")
            .and_then(|pos| {
                String::from_utf8_lossy(&raw[pos + 9..])
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .and_then(|l| l.trim().parse::<usize>().ok())
            })
            .unwrap_or(0);

        let sig_obj_id: u32 = lopdf::Document::load_mem(&raw)
            .map(|d| d.max_id.saturating_add(1))
            .unwrap_or(1000);

        // Append incremental Signature Object + xref + trailer pointing to /Prev
        if !raw.ends_with(b"\n") {
            raw.push(b'\n');
        }
        let sig_offset = raw.len();
        let sig_obj = format!(
            "{} 0 obj\n<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /Name (AcroRust Pro) /Reason (Digitally Signed) {} {} >>\nendobj\n",
            sig_obj_id, br_placeholder, sig_marker
        );
        raw.extend_from_slice(sig_obj.as_bytes());

        let xref_offset = raw.len();
        let trailer = format!(
            "xref\n{} 1\n{:010} 00000 n \ntrailer\n<< /Size {} /Prev {} >>\nstartxref\n{}\n%%EOF\n",
            sig_obj_id,
            sig_offset,
            sig_obj_id + 1,
            prev_xref,
            xref_offset
        );
        raw.extend_from_slice(trailer.as_bytes());

        // Find exact byte offsets of `<0000...>`
        let Some(contents_pos) = raw
            .windows(SIG_HEX_LEN + 2)
            .position(|w| w[0] == b'<' && w[1] == b'0' && w[SIG_HEX_LEN + 1] == b'>')
        else {
            self.crypto_status = "Internal error preparing /Contents placeholder.".to_string();
            return;
        };
        let range1_len = contents_pos;
        let range2_start = contents_pos + SIG_HEX_LEN + 2;
        let range2_len = raw.len().saturating_sub(range2_start);

        let actual_br = format!(
            "/ByteRange [{:010} {:010} {:010} {:010}]",
            0, range1_len, range2_start, range2_len
        );
        if let Some(br_pos) = raw
            .windows(br_placeholder.len())
            .position(|w| w == br_placeholder.as_bytes())
        {
            raw[br_pos..br_pos + actual_br.len()].copy_from_slice(actual_br.as_bytes());
        }

        // Write ByteRange bytes (excluding `<hex>`) to unique temp dir and sign with -passin
        let Ok(_tmp_pades_dir) = tempfile::tempdir() else {
            self.crypto_status = "PAdES failed: temp dir error.".to_string();
            return;
        };
        let tmp_in = _tmp_pades_dir.path().join("byterange.bin");
        let tmp_sig = _tmp_pades_dir.path().join("sig.der");
        let mut to_sign = Vec::with_capacity(range1_len + range2_len);
        to_sign.extend_from_slice(&raw[..range1_len]);
        to_sign.extend_from_slice(&raw[range2_start..]);
        if std::fs::write(&tmp_in, &to_sign).is_err() {
            self.crypto_status = "Failed to write temp byte range.".to_string();
            return;
        }

        if let Err(e) = security::openssl_sign_cms(
            &tmp_in,
            &cert_path,
            &key_path,
            &tmp_sig,
            &self.cert_password,
        ) {
            self.crypto_status = e;
            return;
        }

        let Ok(der) = std::fs::read(&tmp_sig) else {
            return;
        };
        let mut hex: String = der.iter().map(|b| format!("{:02X}", b)).collect();
        if hex.len() > SIG_HEX_LEN {
            self.crypto_status = "Signature exceeded reserved 16KB slot.".to_string();
            return;
        }
        hex.push_str(&"0".repeat(SIG_HEX_LEN - hex.len()));

        // Inject PKCS#7 hex into /Contents <...>
        raw[contents_pos + 1..contents_pos + 1 + SIG_HEX_LEN].copy_from_slice(hex.as_bytes());

        if std::fs::write(&out_path, &raw).is_ok() {
            self.crypto_status = format!(
                "Embedded PAdES PDF saved: {:?}",
                out_path.file_name().unwrap_or_default()
            );
            self.open_file_in_new_tab(out_path);
        } else {
            self.crypto_status = "Failed to write signed PDF.".to_string();
        }
    }

    /// 3. Linux CUPS Print Integration (lpstat -p / lp)
    fn refresh_printers(&mut self) {
        self.printers.clear();
        if let Ok(out) = Command::new("lpstat").arg("-p").output() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("printer ") {
                    if let Some(name) = rest.split_whitespace().next() {
                        self.printers.push(name.to_string());
                    }
                }
            }
        }
        if let Some(first) = self.printers.first() {
            self.selected_printer = first.clone();
        }
        self.show_print_popup = true;
    }

    fn send_to_printer(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        let copies = self.print_copies.parse::<u32>().unwrap_or(1).max(1);
        let mut cmd = Command::new("lp");
        if !self.selected_printer.is_empty() {
            cmd.args(["-d", &self.selected_printer]);
        }
        cmd.args(["-n", &copies.to_string()]).arg(&tab.path);

        match cmd.status() {
            Ok(s) if s.success() => {
                self.status = format!(
                    "Sent {} copy/copies to printer '{}'",
                    copies, self.selected_printer
                );
                self.show_print_popup = false;
            }
            _ => {
                self.status = "Print failed! Check CUPS service (lpstat -p).".to_string();
            }
        }
    }

    fn acrobat_tool_btn(
        ui: &mut egui::Ui,
        label: &str,
        active: bool,
        dark: bool,
    ) -> egui::Response {
        let txt_color = if active {
            egui::Color32::WHITE
        } else if dark {
            egui::Color32::from_rgb(225, 225, 225)
        } else {
            egui::Color32::from_rgb(30, 30, 30)
        };
        ui.add(
            egui::Button::new(egui::RichText::new(label).size(13.0).color(txt_color))
                .fill(if active {
                    ADOBE_BLUE
                } else {
                    egui::Color32::TRANSPARENT
                })
                .min_size(egui::vec2(ui.available_width(), 28.0)),
        )
    }
}

impl eframe::App for AcroApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.share.poll_events();
        egui::SidePanel::right("acro_share_panel")
            .resizable(true)
            .default_width(280.0)
            .show(ctx, |ui| {
                let active_pdf_path = self.tabs.get(self.active_tab).map(|t| t.path.as_path());
                self.share.render_panel(ui, active_pdf_path);
            });
        // Non-blocking poll for background thread thumbnails
        self.poll_thumbnails(ctx);
        self.i18n.render_window(ctx, &mut self.ocr_lang);

        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Z)) {
            self.undo_last();
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::F)) {
            self.show_search = !self.show_search;
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::C)) {
            if let Some(tab) = self.tabs.get(self.active_tab) {
                if !tab.selected_text_preview.is_empty() {
                    ctx.copy_text(tab.selected_text_preview.clone());
                    self.status = "Copied selected text to clipboard!".to_string();
                }
            }
        }

        let header_bg = if self.is_dark_theme {
            egui::Color32::from_rgb(31, 31, 31)
        } else {
            egui::Color32::from_rgb(230, 230, 230)
        };
        let panel_bg = if self.is_dark_theme {
            egui::Color32::from_rgb(42, 42, 42)
        } else {
            egui::Color32::from_rgb(245, 245, 245)
        };
        let canvas_bg = if self.is_dark_theme {
            egui::Color32::from_rgb(56, 56, 56)
        } else {
            egui::Color32::from_rgb(212, 212, 212)
        };

        // 1. TOP HEADER BAR
        egui::TopBottomPanel::top("acro_header")
            .frame(
                egui::Frame::none()
                    .fill(header_bg)
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    egui::Frame::none()
                        .fill(ADOBE_RED)
                        .rounding(4.0)
                        .inner_margin(egui::Margin::symmetric(7.0, 3.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("A")
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            );
                        });
                    ui.label(egui::RichText::new("AcroRust").strong().size(14.0));
                    ui.add_space(10.0);

                    ui.menu_button("Menu", |ui| {
                        if ui.button("Languages...").clicked() {
                            self.i18n.show_window = true;
                            ui.close_menu();
                        }
                        if ui.button("Open PDF...").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .add_filter("PDF", &["pdf"])
                                .pick_file()
                            {
                                self.open_file_in_new_tab(p);
                            }
                            ui.close_menu();
                        }
                        if !self.tabs.is_empty() && ui.button("Save As...").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .add_filter("PDF", &["pdf"])
                                .set_file_name("edited.pdf")
                                .save_file()
                            {
                                self.save_pdf_with_overlays(p);
                            }
                            ui.close_menu();
                        }
                    });

                    ui.separator();
                    let mut close_idx = None;
                    for (i, tab) in self.tabs.iter().enumerate() {
                        let sel = i == self.active_tab;
                        if ui
                            .add(egui::Button::new(format!("📄 {}", tab.title)).fill(if sel {
                                panel_bg
                            } else {
                                egui::Color32::TRANSPARENT
                            }))
                            .clicked()
                        {
                            self.active_tab = i;
                        }
                        if ui.small_button("×").clicked() {
                            close_idx = Some(i);
                        }
                    }
                    if let Some(idx) = close_idx {
                        self.tabs.remove(idx);
                        if self.active_tab >= self.tabs.len() && !self.tabs.is_empty() {
                            self.active_tab = self.tabs.len() - 1;
                        }
                    }
                    if ui.small_button("+").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("PDF", &["pdf"])
                            .pick_file()
                        {
                            self.open_file_in_new_tab(p);
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !self.tabs.is_empty() {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Save PDF").color(egui::Color32::WHITE),
                                    )
                                    .fill(ADOBE_BLUE),
                                )
                                .clicked()
                            {
                                if let Some(p) = rfd::FileDialog::new()
                                    .add_filter("PDF", &["pdf"])
                                    .set_file_name("edited.pdf")
                                    .save_file()
                                {
                                    self.save_pdf_with_overlays(p);
                                }
                            }
                            if ui
                                .selectable_label(self.show_right_panel, "📑")
                                .on_hover_text("Pages / Bookmarks")
                                .clicked()
                            {
                                self.show_right_panel = !self.show_right_panel;
                            }
                            if ui
                                .selectable_label(self.show_search, "🔍")
                                .on_hover_text("Find (Ctrl+F)")
                                .clicked()
                            {
                                self.show_search = !self.show_search;
                            }
                            if ui.button("↩").on_hover_text("Undo (Ctrl+Z)").clicked() {
                                self.undo_last();
                            }
                        }
                        let theme_icon = if self.is_dark_theme {
                            "☀ Light"
                        } else {
                            "🌙 Dark"
                        };
                        if ui
                            .button(theme_icon)
                            .on_hover_text("Switch True Light / Dark Theme")
                            .clicked()
                        {
                            self.is_dark_theme = !self.is_dark_theme;
                            Self::apply_theme(ctx, self.is_dark_theme);
                        }
                    });
                });
            });

        // 2. SECONDARY TOOLBAR
        if !self.tabs.is_empty() {
            egui::TopBottomPanel::top("acro_subbar")
                .frame(
                    egui::Frame::none()
                        .fill(panel_bg)
                        .inner_margin(egui::Margin::symmetric(10.0, 4.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(self.show_all_tools, "All tools")
                            .clicked()
                        {
                            self.show_all_tools = !self.show_all_tools;
                        }
                        ui.separator();
                        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                            ui.label(format!(
                                "Page {} / {}",
                                tab.current_page + 1,
                                tab.total_pages
                            ));
                            ui.separator();
                            if ui.button("－").clicked() {
                                tab.zoom = (tab.zoom - 0.15).max(0.5);
                            }
                            ui.label(format!("{}%", (tab.zoom * 100.0) as i32));
                            if ui.button("＋").clicked() {
                                tab.zoom = (tab.zoom + 0.15).min(3.0);
                            }
                            ui.separator();
                            ui.checkbox(&mut tab.dark_invert_pages, "Invert Page");
                        }
                        if self.show_search {
                            ui.separator();
                            ui.label("Find:");
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut self.search_query)
                                    .desired_width(140.0),
                            );
                            if (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                || ui.button("Go").clicked()
                            {
                                self.run_search();
                            }
                        }
                    });
                });
        }

        // 3. STATUS BAR
        egui::TopBottomPanel::bottom("acro_status")
            .frame(
                egui::Frame::none()
                    .fill(header_bg)
                    .inner_margin(egui::Margin::symmetric(12.0, 4.0)),
            )
            .show(ctx, |ui| {
                ui.label(egui::RichText::new(&self.status).size(12.0));
            });

        // 4. LEFT ALL TOOLS PANEL
        if self.show_all_tools {
            egui::SidePanel::left("all_tools")
                .exact_width(210.0)
                .frame(egui::Frame::none().fill(panel_bg).inner_margin(egui::Margin::symmetric(10.0, 10.0)))
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new("All tools").strong().size(15.0));
                    ui.add_space(6.0);
                    let dark = self.is_dark_theme;
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.label(egui::RichText::new("SELECT & EDIT").size(10.5).weak());
                        if Self::acrobat_tool_btn(ui, "🔤  Select & Copy Text", self.tool == ToolMode::SelectText, dark).clicked() {
                            self.tool = ToolMode::SelectText;
                            self.status = "Drag on any text to copy it (Ctrl+C).".to_string();
                        }
                        if Self::acrobat_tool_btn(ui, "📝  Add Text Box", self.tool == ToolMode::TextBox, dark).clicked() { self.tool = ToolMode::TextBox; }
                        if Self::acrobat_tool_btn(ui, "🖍  Highlight Area", self.tool == ToolMode::Highlight, dark).clicked() { self.tool = ToolMode::Highlight; }
                        if Self::acrobat_tool_btn(ui, "📌  Add Sticky Note", self.tool == ToolMode::StickyNote, dark).clicked() { self.tool = ToolMode::StickyNote; }
                        if Self::acrobat_tool_btn(ui, "✅  Green Checkmark", self.tool == ToolMode::GreenTick, dark).clicked() { self.tool = ToolMode::GreenTick; }
                        if Self::acrobat_tool_btn(ui, "✒  Freehand Pen", self.tool == ToolMode::Freehand, dark).clicked() { self.tool = ToolMode::Freehand; }
                        if Self::acrobat_tool_btn(ui, "▭  Rectangle Shape", self.tool == ToolMode::ShapeRect, dark).clicked() { self.tool = ToolMode::ShapeRect; }
                        if Self::acrobat_tool_btn(ui, "○  Circle Shape", self.tool == ToolMode::ShapeCircle, dark).clicked() { self.tool = ToolMode::ShapeCircle; }
                        if Self::acrobat_tool_btn(ui, "➔  Arrow Shape", self.tool == ToolMode::ShapeArrow, dark).clicked() { self.tool = ToolMode::ShapeArrow; }
                        if Self::acrobat_tool_btn(ui, "📋  Fillable Forms", false, dark).clicked() { self.load_form_fields(); }
                        if Self::acrobat_tool_btn(ui, "🖨  Print PDF (CUPS)", false, dark).clicked() { self.refresh_printers(); }
                        if Self::acrobat_tool_btn(ui, "💧  Add Watermark", false, dark).clicked() {
                            if let Some(out) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("watermarked.pdf").save_file() {
                                self.apply_watermark_all_pages("CONFIDENTIAL", out);
                            }
                        }
                        if Self::acrobat_tool_btn(ui, "🔢  Add Page Numbers", false, dark).clicked() {
                            if let Some(out) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("numbered.pdf").save_file() {
                                self.add_page_numbers_footer(out);
                            }
                        }

                        ui.add_space(10.0);
                        ui.label(egui::RichText::new("SIGN & SECURITY").size(10.5).weak());
                        if Self::acrobat_tool_btn(ui, "✍  Draw E-Signature", false, dark).clicked() { self.show_sign_pad = true; }
                        if !self.saved_signature.is_empty() && Self::acrobat_tool_btn(ui, "📎  Stamp Signature", self.tool == ToolMode::PlaceSign, dark).clicked() { self.tool = ToolMode::PlaceSign; }
                        if Self::acrobat_tool_btn(ui, "🔐  X.509 Digital ID", false, dark).clicked() { self.show_crypto_popup = true; }
                        if Self::acrobat_tool_btn(ui, "⬛  Mark Redaction", self.tool == ToolMode::Redact, dark).clicked() { self.tool = ToolMode::Redact; }
                        if Self::acrobat_tool_btn(ui, "🚫  Apply Redaction", false, dark).clicked() {
                            if let Some(out) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("redacted.pdf").save_file() { self.apply_permanent_redaction(out); }
                        }
                        if Self::acrobat_tool_btn(ui, "🔒  Encrypt (AES-256)", false, dark).clicked() { self.password_mode_unlock = false; self.show_password_popup = true; }
                        if Self::acrobat_tool_btn(ui, "🔓  Unlock PDF", false, dark).clicked() { self.password_mode_unlock = true; self.show_password_popup = true; }

                        ui.add_space(10.0);
                        ui.label(egui::RichText::new("ORGANIZE & OCR").size(10.5).weak());
                        if Self::acrobat_tool_btn(ui, "🔄  Rotate 90°", false, dark).clicked() { self.rotate_current_page(); }
                        if Self::acrobat_tool_btn(ui, "🗑  Delete Page", false, dark).clicked() { self.delete_current_page(); }
                        if Self::acrobat_tool_btn(ui, "✂  Split / Extract", false, dark).clicked() { self.show_split_popup = true; }
                        if Self::acrobat_tool_btn(ui, "➕  Merge PDF", false, dark).clicked() {
                            if let Some(p) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_file() { self.merge_pdf(p); }
                        }
                        if Self::acrobat_tool_btn(ui, "🗜  Compress PDF", false, dark).clicked() {
                            if let Some(out) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("compressed.pdf").save_file() { self.compress_pdf(out); }
                        }
                        if Self::acrobat_tool_btn(ui, "🔍  Offline OCR", false, dark).clicked() { self.run_ocr_on_current_page(); }
                        if Self::acrobat_tool_btn(ui, "📄  Searchable PDF", false, dark).clicked() {
                            if let Some(out) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("searchable.pdf").save_file() { self.make_searchable_pdf(out); }
                        }
                        if Self::acrobat_tool_btn(ui, "⚖  Compare PDFs", false, dark).clicked() {
                            if let Some(other) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_file() { self.compare_with_pdf(other); }
                        }
                        if Self::acrobat_tool_btn(ui, "🖼  Images → PDF", false, dark).clicked() {
                            if let Some(imgs) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg"]).pick_files() {
                                if let Some(out) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("from_images.pdf").save_file() { self.images_to_pdf(imgs, out); }
                            }
                        }
                        if Self::acrobat_tool_btn(ui, "📸  Page → PNG", false, dark).clicked() {
                            if let Some(out) = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name("page.png").save_file() { self.export_current_page_as_png(out); }
                        }
                        ui.add_space(10.0);
                        ui.label(egui::RichText::new("ENTERPRISE").size(10.5).weak());
                        if Self::acrobat_tool_btn(ui, "⚡  Batch Compress", false, dark).clicked() {
                            if let Some(files) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).pick_files() {
                                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                    self.status = enterprise::run_batch_action(&files, "compress", &dir);
                                }
                            }
                        }
                        if Self::acrobat_tool_btn(ui, "🏛  Convert → PDF/A-2b", false, dark).clicked() {
                            if let Some(tab) = self.tabs.get(self.active_tab) {
                                let p = tab.path.clone();
                                if let Some(out) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("archival_pdfa.pdf").save_file() {
                                    self.status = if enterprise::convert_to_pdfa(&p, &out) { "Converted via Ghostscript (not veraPDF-validated).".to_string() } else { "PDF/A conversion failed.".to_string() };
                                }
                            }
                        }
                        if Self::acrobat_tool_btn(ui, "🩺  Preflight Check", false, dark).clicked() {
                            if let Some(tab) = self.tabs.get(self.active_tab) {
                                self.diff_target_name = "Preflight Report".to_string();
                                self.diff_report = enterprise::preflight_check_pdf(&tab.path);
                                self.show_diff_popup = true;
                            }
                        }
                        if Self::acrobat_tool_btn(ui, "♿  Tag Accessibility", false, dark).clicked() {
                            if let Some(tab) = self.tabs.get(self.active_tab) {
                                let p = tab.path.clone();
                                if let Some(out) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name("tagged.pdf").save_file() {
                                    self.status = if enterprise::add_accessibility_tags(&p, &out, "en-US") { "Basic language/MarkInfo metadata added (not full semantic tagging).".to_string() } else { "Tagging failed.".to_string() };
                                }
                            }
                        }
                        if Self::acrobat_tool_btn(ui, "📊  Export → XLSX", false, dark).clicked() {
                            if let Some(tab) = self.tabs.get(self.active_tab) {
                                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                    self.status = match enterprise::export_office_format(&tab.path, &dir, "xlsx") {
                                        Ok(_) => "Exported .xlsx!".to_string(),
                                        Err(e) => e,
                                    };
                                }
                            }
                        }
                        if Self::acrobat_tool_btn(ui, "📽  Export → PPTX", false, dark).clicked() {
                            if let Some(tab) = self.tabs.get(self.active_tab) {
                                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                    self.status = match enterprise::export_office_format(&tab.path, &dir, "pptx") {
                                        Ok(_) => "Exported .pptx!".to_string(),
                                        Err(e) => e,
                                    };
                                }
                            }
                        }
                        if Self::acrobat_tool_btn(ui, "⏱  RFC 3161 Timestamp", false, dark).clicked() {
                            if let Some(tab) = self.tabs.get(self.active_tab) {
                                if let Some(out) = rfd::FileDialog::new().add_filter("TSR", &["tsr"]).set_file_name("timestamp.tsr").save_file() {
                                    self.status = match enterprise::request_tsa_timestamp(&tab.path, "http://timestamp.digicert.com", &out) {
                                        Ok(msg) => msg,
                                        Err(e) => e,
                                    };
                                }
                            }
                        }
                        if Self::acrobat_tool_btn(ui, "📝  Export → DOCX", false, dark).clicked() {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() { self.export_to_docx(dir); }
                        }
                    });
                });
        }

        // 5. RIGHT PANEL: DRAG-AND-DROP THUMBNAILS (Background Rendered) + TOC
        let mut reorder_req: Option<(usize, usize)> = None;
        if self.show_right_panel && !self.tabs.is_empty() {
            egui::SidePanel::right("right_panel")
                .exact_width(160.0)
                .frame(
                    egui::Frame::none()
                        .fill(panel_bg)
                        .inner_margin(egui::Margin::symmetric(8.0, 8.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.show_toc_tab, false, "Pages");
                        ui.selectable_value(&mut self.show_toc_tab, true, "TOC");
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        let tab = &mut self.tabs[self.active_tab];
                        if self.show_toc_tab {
                            let bookmarks: Vec<(String, Option<usize>)> = tab
                                .document
                                .bookmarks()
                                .iter()
                                .map(|b| {
                                    (
                                        b.title().unwrap_or_else(|| "Untitled".to_string()),
                                        b.destination()
                                            .and_then(|d| d.page_index().ok())
                                            .map(|p| p as usize),
                                    )
                                })
                                .collect();
                            if bookmarks.is_empty() {
                                ui.label(
                                    egui::RichText::new("No bookmarks in this PDF.")
                                        .weak()
                                        .size(12.0),
                                );
                            } else {
                                for (title, page_opt) in bookmarks {
                                    let is_active = page_opt == Some(tab.current_page);
                                    let label_text = if let Some(p) = page_opt {
                                        format!("{}  (p.{})", title.trim(), p + 1)
                                    } else {
                                        title.trim().to_string()
                                    };
                                    let resp = ui.add(
                                        egui::Button::new(
                                            egui::RichText::new(label_text).size(12.0).color(
                                                if is_active {
                                                    egui::Color32::WHITE
                                                } else {
                                                    ui.visuals().text_color()
                                                },
                                            ),
                                        )
                                        .fill(if is_active {
                                            ADOBE_BLUE
                                        } else {
                                            egui::Color32::TRANSPARENT
                                        })
                                        .wrap()
                                        .min_size(egui::vec2(ui.available_width(), 22.0)),
                                    );
                                    if let Some(p) = page_opt {
                                        let target = p.min(tab.total_pages.saturating_sub(1));
                                        // Request background thumbnail for hover preview
                                        if !tab.requested_thumbs.contains(&target) {
                                            tab.requested_thumbs.insert(target);
                                            let _ = self.thumb_tx.send(ThumbJob {
                                                tab_id: tab.id,
                                                page_idx: target,
                                                pdf_path: tab.path.clone(),
                                            });
                                        }
                                        // Show live mini page preview on hover
                                        if let Some(tex) = tab.thumbnails.get(&target) {
                                            resp.clone().on_hover_ui(|ui| {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "Page {}",
                                                        target + 1
                                                    ))
                                                    .strong()
                                                    .size(11.0),
                                                );
                                                ui.image((tex.id(), egui::vec2(110.0, 145.0)));
                                            });
                                        }
                                        if resp.clicked() {
                                            tab.current_page = target;
                                            tab.scroll_to_page = Some(target);
                                        }
                                    }
                                    ui.add_space(2.0);
                                }
                            }
                        } else {
                            ui.label(
                                egui::RichText::new("Drag thumbnails to reorder")
                                    .size(10.0)
                                    .weak(),
                            );
                            ui.add_space(4.0);
                            for idx in 0..tab.total_pages {
                                if !tab.thumbnails.contains_key(&idx) {
                                    if let Ok(page) = tab.document.pages().get(idx as u16) {
                                        let config = PdfRenderConfig::new().set_target_width(110);
                                        if let Ok(bitmap) = page.render_with_config(&config) {
                                            let pixels = bitmap.as_image().into_rgba8().into_raw();
                                            let size =
                                                [bitmap.width() as usize, bitmap.height() as usize];
                                            let color_img =
                                                egui::ColorImage::from_rgba_unmultiplied(
                                                    size, &pixels,
                                                );
                                            let handle = ctx.load_texture(
                                                format!("thumb_{}_{}", tab.id, idx),
                                                color_img,
                                                egui::TextureOptions::LINEAR,
                                            );
                                            tab.thumbnails.insert(idx, handle);
                                        }
                                    }
                                }
                                let is_current = idx == tab.current_page;
                                ui.vertical_centered(|ui| {
                                    let resp = if let Some(tex) = tab.thumbnails.get(&idx) {
                                        let frame = if is_current {
                                            egui::Frame::none()
                                                .stroke(egui::Stroke::new(2.0, ADOBE_BLUE))
                                        } else {
                                            egui::Frame::none()
                                                .stroke(egui::Stroke::new(1.0, egui::Color32::GRAY))
                                        };
                                        frame
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::ImageButton::new(tex)
                                                        .frame(false)
                                                        .sense(egui::Sense::click_and_drag()),
                                                )
                                            })
                                            .inner
                                    } else {
                                        ui.add_sized([110.0, 145.0], egui::Button::new("..."))
                                    };

                                    if resp.clicked() {
                                        tab.current_page = idx;
                                        tab.scroll_to_page = Some(idx);
                                    }
                                    if resp.drag_started() {
                                        self.dragged_page_idx = Some(idx);
                                    }
                                    if resp.hovered() && ui.input(|i| i.pointer.any_released()) {
                                        if let Some(from) = self.dragged_page_idx.take() {
                                            if from != idx {
                                                reorder_req = Some((from, idx));
                                            }
                                        }
                                    }
                                    ui.label(
                                        egui::RichText::new(format!("{}", idx + 1)).size(11.0),
                                    );
                                    ui.add_space(6.0);
                                });
                            }
                        }
                    });
                });
        }
        if let Some((from, to)) = reorder_req {
            self.reorder_pages(from, to);
        }

        // POPUPS
        if self.show_diff_popup {
            egui::Window::new(format!("Diff vs {}", self.diff_target_name))
                .default_size([620.0, 420.0])
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(340.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.diff_report)
                                    .code_editor()
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    if ui.button("Close").clicked() {
                        self.show_diff_popup = false;
                    }
                });
        }
        if self.show_crypto_popup {
            egui::Window::new("X.509 Digital Signature")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.cert_password)
                                .password(true)
                                .hint_text("Cert password"),
                        );
                        if ui.button("Generate ID").clicked() && !self.cert_password.is_empty() {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                let pw = self.cert_password.clone();
                                self.generate_self_signed_cert(&pw, dir);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Sign PDF").clicked() {
                            if let Some(k) = rfd::FileDialog::new()
                                .add_filter("Key", &["pem", "key"])
                                .pick_file()
                            {
                                if let Some(c) = rfd::FileDialog::new()
                                    .add_filter("Cert", &["pem", "crt"])
                                    .pick_file()
                                {
                                    self.sign_pdf_with_x509(k, c);
                                }
                            }
                        }
                        if ui.button("Embed PAdES").clicked() {
                            if let Some(k) = rfd::FileDialog::new()
                                .add_filter("Key", &["pem", "key"])
                                .pick_file()
                            {
                                if let Some(c) = rfd::FileDialog::new()
                                    .add_filter("Cert", &["pem", "crt"])
                                    .pick_file()
                                {
                                    if let Some(out) = rfd::FileDialog::new()
                                        .add_filter("PDF", &["pdf"])
                                        .set_file_name("pades_signed.pdf")
                                        .save_file()
                                    {
                                        self.embed_pades_signature(k, c, out);
                                    }
                                }
                            }
                        }
                        if ui.button("Verify Sig").clicked() {
                            if let Some(s) = rfd::FileDialog::new()
                                .add_filter("Sig", &["p7s"])
                                .pick_file()
                            {
                                if let Some(c) = rfd::FileDialog::new()
                                    .add_filter("Cert", &["pem", "crt"])
                                    .pick_file()
                                {
                                    self.verify_pdf_signature(s, c);
                                }
                            }
                        }
                    });
                    if !self.crypto_status.is_empty() {
                        ui.label(&self.crypto_status);
                    }
                    if ui.button("Close").clicked() {
                        self.show_crypto_popup = false;
                    }
                });
        }
        if self.show_password_popup {
            let t = if self.password_mode_unlock {
                "Unlock PDF"
            } else {
                "Encrypt PDF (AES-256)"
            };
            egui::Window::new(t).collapsible(false).show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.password_input).password(true));
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() && !self.password_input.is_empty() {
                        if let Some(out) = rfd::FileDialog::new()
                            .add_filter("PDF", &["pdf"])
                            .set_file_name("output.pdf")
                            .save_file()
                        {
                            let pw = self.password_input.clone();
                            self.encrypt_or_unlock_pdf(&pw, self.password_mode_unlock, out);
                        }
                        self.password_input.clear();
                        self.show_password_popup = false;
                    }
                    if ui.button("Cancel").clicked() {
                        self.show_password_popup = false;
                    }
                });
            });
        }
        if self.show_text_popup {
            egui::Window::new("Add Text Box")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.text_edit_singleline(&mut self.text_input);
                    ui.horizontal(|ui| {
                        if ui.button("Insert").clicked() && !self.text_input.trim().is_empty() {
                            if let (Some((pg, nx, ny)), Some(tab)) =
                                (self.pending_pos, self.tabs.get_mut(self.active_tab))
                            {
                                tab.texts.entry(pg).or_default().push(TextStamp {
                                    nx,
                                    ny,
                                    text: self.text_input.clone(),
                                    font_size: 14.0,
                                });
                                tab.undo_stack.push(UndoAction::Text(pg));
                            }
                            self.text_input.clear();
                            self.show_text_popup = false;
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_text_popup = false;
                        }
                    });
                });
        }
        if self.show_note_popup {
            egui::Window::new("Add Sticky Note")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.text_edit_multiline(&mut self.note_input);
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() && !self.note_input.trim().is_empty() {
                            if let (Some((pg, nx, ny)), Some(tab)) =
                                (self.pending_pos, self.tabs.get_mut(self.active_tab))
                            {
                                tab.notes.entry(pg).or_default().push(StickyNoteStamp {
                                    nx,
                                    ny,
                                    note: self.note_input.clone(),
                                });
                                tab.undo_stack.push(UndoAction::Note(pg));
                            }
                            self.note_input.clear();
                            self.show_note_popup = false;
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_note_popup = false;
                        }
                    });
                });
        }
        if self.show_split_popup {
            egui::Window::new("Split / Extract")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("From:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.split_from).desired_width(45.0),
                        );
                        ui.label("To:");
                        ui.add(egui::TextEdit::singleline(&mut self.split_to).desired_width(45.0));
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Extract").clicked() {
                            let f = self.split_from.parse::<u32>().unwrap_or(1);
                            let t = self.split_to.parse::<u32>().unwrap_or(f);
                            if let Some(out) = rfd::FileDialog::new()
                                .add_filter("PDF", &["pdf"])
                                .set_file_name("extracted.pdf")
                                .save_file()
                            {
                                self.split_pdf(f, t, out);
                            }
                            self.show_split_popup = false;
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_split_popup = false;
                        }
                    });
                });
        }
        if self.show_sign_pad {
            egui::Window::new("Draw E-Signature")
                .collapsible(false)
                .show(ctx, |ui| {
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(360.0, 140.0), egui::Sense::drag());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 6.0, egui::Color32::WHITE);
                    if resp.drag_started() {
                        self.pad_strokes.push(Vec::new());
                    }
                    if resp.dragged() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            if let Some(last) = self.pad_strokes.last_mut() {
                                last.push((
                                    ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0),
                                    ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0),
                                ));
                            }
                        }
                    }
                    for st in &self.pad_strokes {
                        if st.len() >= 2 {
                            let pts: Vec<_> = st
                                .iter()
                                .map(|(x, y)| {
                                    egui::pos2(
                                        rect.left() + x * rect.width(),
                                        rect.top() + y * rect.height(),
                                    )
                                })
                                .collect();
                            painter.add(egui::Shape::line(
                                pts,
                                egui::Stroke::new(2.5, egui::Color32::from_rgb(10, 25, 140)),
                            ));
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Clear").clicked() {
                            self.pad_strokes.clear();
                        }
                        if ui.button("Use").clicked() {
                            self.saved_signature = self.pad_strokes.clone();
                            self.show_sign_pad = false;
                            self.tool = ToolMode::PlaceSign;
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_sign_pad = false;
                        }
                    });
                });
        }
        if self.show_ocr_popup {
            egui::Window::new("Offline OCR (Tesseract 5.5)")
                .default_size([520.0, 380.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        for (code, label) in self.i18n.installed_ocr_options() {
                            ui.selectable_value(&mut self.ocr_lang, code, label);
                        }
                        if ui.button("Re-run").clicked() {
                            self.run_ocr_on_current_page();
                        }
                    });
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.ocr_output)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    ui.horizontal(|ui| {
                        if ui.button("Copy All").clicked() {
                            ctx.copy_text(self.ocr_output.clone());
                        }
                        if ui.button("Close").clicked() {
                            self.show_ocr_popup = false;
                        }
                    });
                });
        }

        if self.show_forms_popup {
            egui::Window::new("Interactive Fillable Forms (AcroForms)")
                .default_size([440.0, 360.0])
                .show(ctx, |ui| {
                    if self.form_fields.is_empty() {
                        ui.label("No fillable /AcroForm fields detected in this PDF.");
                    } else {
                        egui::ScrollArea::vertical()
                            .max_height(260.0)
                            .show(ui, |ui| {
                                for field in &mut self.form_fields {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(&field.name).strong());
                                        if field.is_checkbox {
                                            ui.checkbox(&mut field.checked, "Checked");
                                        } else {
                                            ui.text_edit_singleline(&mut field.value);
                                        }
                                    });
                                }
                            });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        if !self.form_fields.is_empty() && ui.button("Save Filled PDF").clicked() {
                            if let Some(out) = rfd::FileDialog::new()
                                .add_filter("PDF", &["pdf"])
                                .set_file_name("filled_form.pdf")
                                .save_file()
                            {
                                self.save_filled_form(out);
                            }
                        }
                        if ui.button("Close").clicked() {
                            self.show_forms_popup = false;
                        }
                    });
                });
        }
        if self.show_print_popup {
            egui::Window::new("Print PDF (Linux CUPS / lp)")
                .collapsible(false)
                .show(ctx, |ui| {
                    if self.printers.is_empty() {
                        ui.label("No CUPS printers found. Will send to default system printer.");
                    } else {
                        egui::ComboBox::from_label("Printer")
                            .selected_text(&self.selected_printer)
                            .show_ui(ui, |ui| {
                                for p in &self.printers {
                                    ui.selectable_value(&mut self.selected_printer, p.clone(), p);
                                }
                            });
                    }
                    ui.horizontal(|ui| {
                        ui.label("Copies:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.print_copies).desired_width(45.0),
                        );
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Print Now").clicked() {
                            self.send_to_printer();
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_print_popup = false;
                        }
                    });
                });
        }
        // 6. MAIN CONTINUOUS VERTICAL SCROLL PDF CANVAS
        // Adobe-style Digital Signature Verification Banner
        if let Some(tab) = self.tabs.get(self.active_tab) {
            if !tab.sig_reports.is_empty() {
                let any_invalid = tab.sig_reports.iter().any(|r| r.status == sig_verify::VerifyStatus::Invalid);
                let any_warning = tab.sig_reports.iter().any(|r| r.status == sig_verify::VerifyStatus::Warning);
                let (bg, fg, icon, headline) = if any_invalid {
                    (
                        egui::Color32::from_rgb(72, 24, 24),
                        egui::Color32::from_rgb(255, 190, 190),
                        "🔴",
                        "Invalid signature or document modified after signing.",
                    )
                } else if any_warning {
                    (
                        egui::Color32::from_rgb(72, 58, 18),
                        egui::Color32::from_rgb(255, 232, 160),
                        "🟡",
                        "Signature validity unknown (CA chain incomplete or revocation unchecked).",
                    )
                } else {
                    (
                        egui::Color32::from_rgb(18, 62, 34),
                        egui::Color32::from_rgb(180, 255, 200),
                        "🟢",
                        "Signed and all signatures are valid and trusted.",
                    )
                };

                egui::TopBottomPanel::top("sig_verify_banner")
                    .frame(egui::Frame::none().fill(bg).inner_margin(egui::Margin::symmetric(12.0, 6.0)))
                    .show(ctx, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(format!("{}  {}", icon, headline)).strong().color(fg));
                            let mut export_req: Option<(PathBuf, sig_verify::SignatureReport)> = None;
                            for r in &tab.sig_reports {
                                let signer = r.signer_cn.as_deref().unwrap_or("Unknown signer");
                                ui.label(egui::RichText::new(format!("• {} ({}) — {}", r.field_name, signer, r.summary)).color(fg));
                                for d in &r.details {
                                    ui.label(egui::RichText::new(format!("    ↳ {}", d)).small().color(fg));
                                }
                                if r.status == sig_verify::VerifyStatus::Valid {
                                    if ui.button("Save Validated Copy (Browser Green Tick)").clicked() {
                                        export_req = Some((tab.path.clone(), r.clone()));
                                    }
                                }
                            }
                            if let Some((src_path, rep)) = export_req {
                                if let Some(out) = rfd::FileDialog::new()
                                    .add_filter("PDF", &["pdf"])
                                    .set_file_name("validated_green_tick.pdf")
                                    .save_file()
                                {
                                    let _ = sig_verify::save_validated_copy(&src_path, &out, &rep);
                                }
                            }
                        });
                    });
            }
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(canvas_bg)
                    .inner_margin(egui::Margin::same(14.0)),
            )
            .show(ctx, |ui| {
                let Some(tab) = self.tabs.get_mut(self.active_tab) else {
                    ui.vertical_centered(|ui| {
                        ui.add_space(120.0);
                        ui.heading(
                            egui::RichText::new("Welcome to AcroRust v1.0 Pro")
                                .size(28.0)
                                .strong(),
                        );
                        ui.add_space(16.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("  Open PDF Document  ")
                                        .size(15.0)
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(ADOBE_RED)
                                .min_size(egui::vec2(220.0, 42.0)),
                            )
                            .clicked()
                        {
                            if let Some(p) = rfd::FileDialog::new()
                                .add_filter("PDF", &["pdf"])
                                .pick_file()
                            {
                                self.open_file_in_new_tab(p);
                            }
                        }
                    });
                    return;
                };

                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            let visible_rect = ui.clip_rect();
                            for page_idx in 0..tab.total_pages {
                                let (pw, ph) = tab
                                    .page_sizes
                                    .get(page_idx)
                                    .copied()
                                    .unwrap_or((595.0, 842.0));
                                let desired = egui::vec2(pw * tab.zoom, ph * tab.zoom);
                                let sense = if matches!(
                                    self.tool,
                                    ToolMode::Highlight
                                        | ToolMode::Redact
                                        | ToolMode::SelectText
                                        | ToolMode::Freehand
                                        | ToolMode::ShapeRect
                                        | ToolMode::ShapeCircle
                                        | ToolMode::ShapeArrow
                                ) {
                                    egui::Sense::click_and_drag()
                                } else {
                                    egui::Sense::click()
                                };
                                let (rect, response) = ui.allocate_exact_size(desired, sense);
                                if tab.scroll_to_page == Some(page_idx) {
                                    ui.scroll_to_rect(rect, Some(egui::Align::TOP));
                                    tab.scroll_to_page = None;
                                }

                                // Lazy render only pages currently visible in viewport
                                let is_visible = rect.intersects(visible_rect.expand(400.0));
                                if is_visible {
                                    tab.current_page = page_idx;
                                    Self::ensure_page_rendered(tab, page_idx, ctx);
                                }

                                // Drop shadow
                                ui.painter().rect_filled(
                                    rect.translate(egui::vec2(3.0, 3.0)),
                                    2.0,
                                    egui::Color32::from_rgba_unmultiplied(0, 0, 0, 90),
                                );

                                if let Some(tex) = tab.page_textures.get(&page_idx) {
                                    ui.painter().image(
                                        tex.id(),
                                        rect,
                                        egui::Rect::from_min_max(
                                            egui::pos2(0.0, 0.0),
                                            egui::pos2(1.0, 1.0),
                                        ),
                                        egui::Color32::WHITE,
                                    );
                                } else {
                                    ui.painter().rect_filled(rect, 2.0, egui::Color32::WHITE);
                                }

                                // Handle Drag (Select Text / Highlight / Redact)
                                if matches!(
                                    self.tool,
                                    ToolMode::Highlight
                                        | ToolMode::Redact
                                        | ToolMode::SelectText
                                        | ToolMode::Freehand
                                        | ToolMode::ShapeRect
                                        | ToolMode::ShapeCircle
                                        | ToolMode::ShapeArrow
                                ) {
                                    if response.drag_started() {
                                        if let Some(pos) = response.interact_pointer_pos() {
                                            self.drag_start = Some((
                                                page_idx,
                                                ((pos.x - rect.left()) / rect.width())
                                                    .clamp(0.0, 1.0),
                                                ((pos.y - rect.top()) / rect.height())
                                                    .clamp(0.0, 1.0),
                                            ));
                                        }
                                    }
                                    if self.tool == ToolMode::Freehand && response.drag_started() {
                                        if let Some(pos) = response.interact_pointer_pos() {
                                            let nx = ((pos.x - rect.left()) / rect.width())
                                                .clamp(0.0, 1.0);
                                            let ny = ((pos.y - rect.top()) / rect.height())
                                                .clamp(0.0, 1.0);
                                            tab.freehands.entry(page_idx).or_default().push(
                                                FreehandStroke {
                                                    points: vec![(nx, ny)],
                                                },
                                            );
                                            tab.undo_stack.push(UndoAction::Freehand(page_idx));
                                        }
                                    }
                                    if self.tool == ToolMode::Freehand && response.dragged() {
                                        if let Some(pos) = response.interact_pointer_pos() {
                                            let nx = ((pos.x - rect.left()) / rect.width())
                                                .clamp(0.0, 1.0);
                                            let ny = ((pos.y - rect.top()) / rect.height())
                                                .clamp(0.0, 1.0);
                                            if let Some(last) = tab
                                                .freehands
                                                .get_mut(&page_idx)
                                                .and_then(|v| v.last_mut())
                                            {
                                                last.points.push((nx, ny));
                                            }
                                        }
                                    }
                                    if response.drag_stopped() {
                                        if let (Some((start_pg, nx1, ny1)), Some(pos)) = (
                                            self.drag_start.take(),
                                            response.interact_pointer_pos(),
                                        ) {
                                            if start_pg == page_idx {
                                                let nx2 = ((pos.x - rect.left()) / rect.width())
                                                    .clamp(0.0, 1.0);
                                                let ny2 = ((pos.y - rect.top()) / rect.height())
                                                    .clamp(0.0, 1.0);
                                                match self.tool {
                                                    ToolMode::SelectText => {
                                                        let extracted = Self::extract_text_in_rect(
                                                            tab, page_idx, nx1, ny1, nx2, ny2,
                                                        );
                                                        if !extracted.trim().is_empty() {
                                                            ctx.copy_text(extracted.clone());
                                                            tab.selected_text_preview = extracted;
                                                            self.status = format!(
                                                                "Copied {} chars to clipboard!",
                                                                tab.selected_text_preview.len()
                                                            );
                                                        }
                                                    }
                                                    ToolMode::Redact => {
                                                        tab.redactions
                                                            .entry(page_idx)
                                                            .or_default()
                                                            .push(HighlightRect {
                                                                nx1,
                                                                ny1,
                                                                nx2,
                                                                ny2,
                                                            });
                                                        tab.undo_stack
                                                            .push(UndoAction::Redact(page_idx));
                                                    }
                                                    ToolMode::Highlight => {
                                                        tab.highlights
                                                            .entry(page_idx)
                                                            .or_default()
                                                            .push(HighlightRect {
                                                                nx1,
                                                                ny1,
                                                                nx2,
                                                                ny2,
                                                            });
                                                        tab.undo_stack
                                                            .push(UndoAction::Highlight(page_idx));
                                                    }
                                                    ToolMode::ShapeRect => {
                                                        tab.shapes
                                                            .entry(page_idx)
                                                            .or_default()
                                                            .push(ShapeStamp {
                                                                kind: ShapeKind::Rect,
                                                                nx1,
                                                                ny1,
                                                                nx2,
                                                                ny2,
                                                            });
                                                        tab.undo_stack
                                                            .push(UndoAction::Shape(page_idx));
                                                    }
                                                    ToolMode::ShapeCircle => {
                                                        tab.shapes
                                                            .entry(page_idx)
                                                            .or_default()
                                                            .push(ShapeStamp {
                                                                kind: ShapeKind::Circle,
                                                                nx1,
                                                                ny1,
                                                                nx2,
                                                                ny2,
                                                            });
                                                        tab.undo_stack
                                                            .push(UndoAction::Shape(page_idx));
                                                    }
                                                    ToolMode::ShapeArrow => {
                                                        tab.shapes
                                                            .entry(page_idx)
                                                            .or_default()
                                                            .push(ShapeStamp {
                                                                kind: ShapeKind::Arrow,
                                                                nx1,
                                                                ny1,
                                                                nx2,
                                                                ny2,
                                                            });
                                                        tab.undo_stack
                                                            .push(UndoAction::Shape(page_idx));
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        }
                                    }
                                }

                                // Handle Clicks
                                if response.clicked() {
                                    if let Some(pos) = response.interact_pointer_pos() {
                                        let nx =
                                            ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                                        let ny =
                                            ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                                        match self.tool {
                                            ToolMode::GreenTick => {
                                                tab.ticks
                                                    .entry(page_idx)
                                                    .or_default()
                                                    .push(GreenTickStamp { nx, ny });
                                                tab.undo_stack.push(UndoAction::Tick(page_idx));
                                            }
                                            ToolMode::PlaceSign => {
                                                if !self.saved_signature.is_empty() {
                                                    tab.signs.entry(page_idx).or_default().push(
                                                        SignStamp {
                                                            nx,
                                                            ny,
                                                            strokes: self.saved_signature.clone(),
                                                        },
                                                    );
                                                    tab.undo_stack.push(UndoAction::Sign(page_idx));
                                                }
                                            }
                                            ToolMode::TextBox => {
                                                self.pending_pos = Some((page_idx, nx, ny));
                                                self.show_text_popup = true;
                                            }
                                            ToolMode::StickyNote => {
                                                self.pending_pos = Some((page_idx, nx, ny));
                                                self.show_note_popup = true;
                                            }
                                            _ => {}
                                        }
                                    }
                                }

                                // Overlays
                                if let Some(list) = tab.highlights.get(&page_idx) {
                                    for h in list {
                                        let r = egui::Rect::from_min_max(
                                            egui::pos2(
                                                rect.left() + h.nx1.min(h.nx2) * rect.width(),
                                                rect.top() + h.ny1.min(h.ny2) * rect.height(),
                                            ),
                                            egui::pos2(
                                                rect.left() + h.nx1.max(h.nx2) * rect.width(),
                                                rect.top() + h.ny1.max(h.ny2) * rect.height(),
                                            ),
                                        );
                                        ui.painter().rect_filled(
                                            r,
                                            2.0,
                                            egui::Color32::from_rgba_unmultiplied(255, 240, 60, 95),
                                        );
                                    }
                                }
                                if let Some(list) = tab.redactions.get(&page_idx) {
                                    for b in list {
                                        let r = egui::Rect::from_min_max(
                                            egui::pos2(
                                                rect.left() + b.nx1.min(b.nx2) * rect.width(),
                                                rect.top() + b.ny1.min(b.ny2) * rect.height(),
                                            ),
                                            egui::pos2(
                                                rect.left() + b.nx1.max(b.nx2) * rect.width(),
                                                rect.top() + b.ny1.max(b.ny2) * rect.height(),
                                            ),
                                        );
                                        ui.painter().rect_filled(r, 0.0, egui::Color32::BLACK);
                                    }
                                }
                                if let Some(list) = tab.ticks.get(&page_idx) {
                                    for t in list {
                                        let cx = rect.left() + t.nx * rect.width();
                                        let cy = rect.top() + t.ny * rect.height();
                                        let s = 14.0 * tab.zoom;
                                        ui.painter().add(egui::Shape::line(
                                            vec![
                                                egui::pos2(cx - s * 0.5, cy),
                                                egui::pos2(cx - s * 0.1, cy + s * 0.45),
                                                egui::pos2(cx + s * 0.65, cy - s * 0.55),
                                            ],
                                            egui::Stroke::new(
                                                3.2 * tab.zoom,
                                                egui::Color32::from_rgb(0, 165, 38),
                                            ),
                                        ));
                                    }
                                }
                                // Adobe-style on-page digital signature verification overlay
                                let (pw, ph) = tab.page_sizes.get(page_idx).copied().unwrap_or((595.0, 842.0));
                                for rep in &tab.sig_reports {
                                    if let Some([x1, y1, x2, y2]) = rep.rect {
                                        let min_x = x1.min(x2) / pw;
                                        let max_x = x1.max(x2) / pw;
                                        // PDF origin is bottom-left; egui origin is top-left
                                        let min_y = 1.0 - (y1.max(y2) / ph);
                                        let max_y = 1.0 - (y1.min(y2) / ph);
                                        let sr = egui::Rect::from_min_max(
                                            egui::pos2(rect.left() + min_x * rect.width(), rect.top() + min_y * rect.height()),
                                            egui::pos2(rect.left() + max_x * rect.width(), rect.top() + max_y * rect.height()),
                                        );
                                        // Clean Adobe-style white background with watermark tick behind text
                                        let (bg, icon_col, title_txt) = match rep.status {
                                            sig_verify::VerifyStatus::Valid => (
                                                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 235),
                                                egui::Color32::from_rgba_unmultiplied(0, 165, 38, 220),
                                                "Signature valid",
                                            ),
                                            sig_verify::VerifyStatus::Warning => (
                                                egui::Color32::from_rgba_unmultiplied(255, 252, 235, 235),
                                                egui::Color32::from_rgba_unmultiplied(210, 145, 0, 220),
                                                "Validity unknown",
                                            ),
                                            sig_verify::VerifyStatus::Invalid => (
                                                egui::Color32::from_rgba_unmultiplied(255, 240, 240, 235),
                                                egui::Color32::from_rgba_unmultiplied(200, 25, 25, 220),
                                                "Invalid signature",
                                            ),
                                        };
                                        ui.painter().rect_filled(sr, 0.0, bg);
                                        // Adobe Acrobat-style deep green checkmark centered at exact middle + black bottom border
                                        if rep.status == sig_verify::VerifyStatus::Valid {
                                            let cx = sr.center().x;
                                            let cy = sr.center().y;
                                            let s = sr.height().min(sr.width()) * 0.44;
                                            let p0 = egui::pos2(cx - s * 0.65, cy + s * 0.04);
                                            let p1 = egui::pos2(cx - s * 0.14, cy + s * 0.56);
                                            let p2 = egui::pos2(cx + s * 0.70, cy - s * 0.56);
                                            let p3 = egui::pos2(cx + s * 0.52, cy - s * 0.68);
                                            let p4 = egui::pos2(cx - s * 0.14, cy + s * 0.22);
                                            let p5 = egui::pos2(cx - s * 0.48, cy - s * 0.12);
                                            let fill = egui::Color32::from_rgb(0, 128, 32);
                                            let outline = egui::Color32::from_rgb(0, 80, 18);
                                            ui.painter().add(egui::Shape::convex_polygon(vec![p0, p1, p4, p5], fill, egui::Stroke::NONE));
                                            ui.painter().add(egui::Shape::convex_polygon(vec![p1, p2, p3, p4], fill, egui::Stroke::NONE));
                                            ui.painter().add(egui::Shape::closed_line(
                                                vec![p0, p1, p2, p3, p4, p5],
                                                egui::Stroke::new((s * 0.03).max(0.8), outline),
                                            ));
                                        }
                                        else {
                                            let sym = if rep.status == sig_verify::VerifyStatus::Warning { "?" } else { "✖" };
                                            ui.painter().text(
                                                egui::pos2(sr.left() + sr.width() * 0.58, sr.center().y),
                                                egui::Align2::CENTER_CENTER,
                                                sym,
                                                egui::FontId::proportional((sr.height() * 0.72).max(16.0)),
                                                icon_col,
                                            );
                                        }
                                        // Crisp black bottom border (exact Adobe structure)
                                        ui.painter().line_segment(
                                            [egui::pos2(sr.left(), sr.bottom()), egui::pos2(sr.right(), sr.bottom())],
                                            egui::Stroke::new((1.2 * tab.zoom).max(1.0), egui::Color32::BLACK),
                                        );
                                        // Left-aligned clean typography (clipped inside sr so nothing overflows)
                                        let clip_painter = ui.painter().with_clip_rect(sr);
                                        let title_sz = (sr.height() * 0.24).clamp(8.5, 14.0);
                                        let body_sz = (sr.height() * 0.145).clamp(6.5, 9.5);
                                        clip_painter.text(
                                            egui::pos2(sr.left() + 3.0 * tab.zoom, sr.top() + 2.0 * tab.zoom),
                                            egui::Align2::LEFT_TOP,
                                            title_txt,
                                            egui::FontId::proportional(title_sz),
                                            egui::Color32::from_rgb(20, 20, 20),
                                        );
                                        let mut meta_lines = vec!["Digitally Signed.".to_string()];
                                        if let Some(cn) = &rep.signer_cn {
                                            meta_lines.push(format!("Name: {}", cn));
                                        }
                                        if let Some(dt) = &rep.sign_date {
                                            meta_lines.push(format!("Date: {}", dt));
                                        }
                                        if let Some(rs) = &rep.reason {
                                            meta_lines.push(format!("Reason: {}", rs));
                                        }
                                        if let Some(lc) = &rep.location {
                                            meta_lines.push(format!("Location: {}", lc));
                                        }
                                        clip_painter.text(
                                            egui::pos2(sr.left() + 3.0 * tab.zoom, sr.top() + title_sz * 1.15 + 2.0 * tab.zoom),
                                            egui::Align2::LEFT_TOP,
                                            meta_lines.join("\n"),
                                            egui::FontId::proportional((sr.height() * 0.115).clamp(5.8, 8.2)),
                                            egui::Color32::from_rgb(28, 28, 28),
                                        );
                                    }
                                }
                                if let Some(list) = tab.signs.get(&page_idx) {
                                    for sig in list {
                                        let bw = 120.0 * tab.zoom;
                                        let bh = 45.0 * tab.zoom;
                                        let ox = rect.left() + sig.nx * rect.width() - bw * 0.5;
                                        let oy = rect.top() + sig.ny * rect.height() - bh * 0.5;
                                        for st in &sig.strokes {
                                            if st.len() >= 2 {
                                                let pts: Vec<_> = st
                                                    .iter()
                                                    .map(|(sx, sy)| {
                                                        egui::pos2(ox + sx * bw, oy + sy * bh)
                                                    })
                                                    .collect();
                                                ui.painter().add(egui::Shape::line(
                                                    pts,
                                                    egui::Stroke::new(
                                                        2.0 * tab.zoom,
                                                        egui::Color32::from_rgb(10, 25, 140),
                                                    ),
                                                ));
                                            }
                                        }
                                    }
                                }
                                if let Some(list) = tab.texts.get(&page_idx) {
                                    for tx in list {
                                        ui.painter().text(
                                            egui::pos2(
                                                rect.left() + tx.nx * rect.width(),
                                                rect.top() + tx.ny * rect.height(),
                                            ),
                                            egui::Align2::LEFT_TOP,
                                            &tx.text,
                                            egui::FontId::proportional(tx.font_size * tab.zoom),
                                            if tab.dark_invert_pages {
                                                egui::Color32::YELLOW
                                            } else {
                                                egui::Color32::BLACK
                                            },
                                        );
                                    }
                                }
                                if let Some(list) = tab.freehands.get(&page_idx) {
                                    for stroke in list {
                                        if stroke.points.len() >= 2 {
                                            let pts: Vec<_> = stroke
                                                .points
                                                .iter()
                                                .map(|(px, py)| {
                                                    egui::pos2(
                                                        rect.left() + px * rect.width(),
                                                        rect.top() + py * rect.height(),
                                                    )
                                                })
                                                .collect();
                                            ui.painter().add(egui::Shape::line(
                                                pts,
                                                egui::Stroke::new(2.2 * tab.zoom, ADOBE_RED),
                                            ));
                                        }
                                    }
                                }
                                if let Some(list) = tab.shapes.get(&page_idx) {
                                    for sh in list {
                                        let p1 = egui::pos2(
                                            rect.left() + sh.nx1 * rect.width(),
                                            rect.top() + sh.ny1 * rect.height(),
                                        );
                                        let p2 = egui::pos2(
                                            rect.left() + sh.nx2 * rect.width(),
                                            rect.top() + sh.ny2 * rect.height(),
                                        );
                                        let st = egui::Stroke::new(2.2 * tab.zoom, ADOBE_BLUE);
                                        match sh.kind {
                                            ShapeKind::Rect => {
                                                ui.painter().rect_stroke(
                                                    egui::Rect::from_two_pos(p1, p2),
                                                    0.0,
                                                    st,
                                                );
                                            }
                                            ShapeKind::Circle => {
                                                let c = p1 + (p2 - p1) * 0.5;
                                                let r = (p2 - p1).length() * 0.5;
                                                ui.painter().circle_stroke(c, r, st);
                                            }
                                            ShapeKind::Arrow => {
                                                ui.painter().arrow(p1, p2 - p1, st);
                                            }
                                        }
                                    }
                                }
                                if let Some(list) = tab.notes.get(&page_idx) {
                                    for n in list {
                                        let pos = egui::pos2(
                                            rect.left() + n.nx * rect.width(),
                                            rect.top() + n.ny * rect.height(),
                                        );
                                        let icon_rect = egui::Rect::from_center_size(
                                            pos,
                                            egui::vec2(24.0, 24.0),
                                        );
                                        ui.painter().rect_filled(
                                            icon_rect,
                                            4.0,
                                            egui::Color32::from_rgb(255, 220, 60),
                                        );
                                        ui.painter().text(
                                            pos,
                                            egui::Align2::CENTER_CENTER,
                                            "📝",
                                            egui::FontId::proportional(14.0),
                                            egui::Color32::BLACK,
                                        );
                                        if ui.rect_contains_pointer(icon_rect) {
                                            egui::show_tooltip_at_pointer(
                                                ctx,
                                                ui.layer_id(),
                                                egui::Id::new(format!(
                                                    "{}-{}-{}",
                                                    page_idx, n.nx, n.ny
                                                )),
                                                |ui| {
                                                    ui.label(&n.note);
                                                },
                                            );
                                        }
                                    }
                                }

                                ui.add_space(18.0);
                            }
                        });
                    });
            });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1420.0, 880.0])
            .with_transparent(false),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "AcroRust v1.0 Pro - Adobe-Style PDF Suite",
        options,
        Box::new(|cc| Ok(Box::new(AcroApp::new(cc)))),
    )
}
