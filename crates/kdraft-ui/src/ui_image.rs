//! Pictures in the editor: Insert > Image... (choose a file, click to
//! place), files dropped on the canvas, paste from the clipboard (a
//! bitmap, or text naming picture files), corner handles that resize a
//! picture, and the inspector's Image section.
//!
//! Clipboard: egui turns Ctrl+V (and Edit > Paste through
//! `ViewportCommand::RequestPaste`) into `Event::Paste` (text) or
//! `Event::PasteImage` (a bitmap); tests feed those events directly, so
//! no clipboard is needed to test this.

use std::path::{Path, PathBuf};

use eframe::egui;
use kdraft_board::geom::{BBox, Point};
use kdraft_doc::{GraphicShape, Item};
use serde_json::json;

use crate::app::App;
use crate::handles::{EditHandle, HandleKind};
use crate::strings as S;
use crate::theme::text;
use crate::tools::ToolKind;
use crate::widgets::{self as w, Lead};

/// The picture files named in pasted text: one path (or `file://` URI)
/// per line, each an existing picture file. Empty when any line is not.
pub fn picture_paths(text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let l = line.trim_matches('"');
        let p = match l.strip_prefix("file://") {
            Some(rest) => PathBuf::from(percent_decode(rest)),
            None => PathBuf::from(l),
        };
        if !(p.is_absolute() && p.is_file() && kdraft_render::picture::is_picture_file(&p)) {
            return Vec::new();
        }
        out.push(p);
    }
    out
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl App {
    /// Insert > Image...: the chosen files wait for a click on the page.
    pub fn start_image_placement(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let area = self
            .s
            .current_page_index()
            .and_then(|i| self.s.drawing_area(i));
        self.pending_sizes = paths
            .iter()
            .filter_map(|p| self.s.pictures.info(&p.to_string_lossy()).ok())
            .map(|i| kdraft_engine::commands_image::fit_size(i.natural_mm.0, i.natural_mm.1, area))
            .collect();
        self.pending_images = paths;
        self.set_tool(ToolKind::Image);
        self.info(S::IMAGE_PLACE);
    }

    /// Adds the picture files centred at `at` (one undo step, several side
    /// by side) and selects them.
    pub fn place_images(&mut self, paths: &[PathBuf], at: Point) -> bool {
        if paths.is_empty() {
            return false;
        }
        let list: Vec<String> = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        self.cmd(
            "item.add_image",
            json!({ "paths": list, "at": [at.x, at.y] }),
        )
    }

    /// Edit > Paste: asks the platform for the clipboard; the answer comes
    /// back as a paste event.
    pub fn request_paste(&mut self) {
        self.paste_requested = true;
    }

    /// The sheet point for something pasted: the pointer over the canvas,
    /// else the middle of the visible canvas.
    fn paste_point(&self, ctx: &egui::Context) -> Point {
        let o = self.canvas_origin;
        let (vw, vh) = self.viewport;
        let over = ctx.input(|i| i.pointer.hover_pos()).and_then(|p| {
            let s = Point::new(f64::from(p.x) - o.x, f64::from(p.y) - o.y);
            (s.x >= 0.0 && s.y >= 0.0 && s.x <= vw && s.y <= vh).then_some(s)
        });
        self.camera
            .to_sheet(over.unwrap_or(Point::new(vw / 2.0, vh / 2.0)))
    }

    /// Paste events of this frame: a bitmap becomes a PNG next to the
    /// document and an image item; text naming picture files places them.
    /// Nothing happens while a text field has the keyboard (it takes the
    /// paste itself).
    pub(crate) fn paste_events(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.paste_requested) {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
        if ctx.egui_wants_keyboard_input() || self.text_edit.is_some() || self.label_edit.is_some()
        {
            return;
        }
        let events: Vec<egui::Event> = ctx.input(|i| {
            i.events
                .iter()
                .filter(|e| matches!(e, egui::Event::Paste(_) | egui::Event::PasteImage(_)))
                .cloned()
                .collect()
        });
        for e in events {
            if self.s.current_page().is_none() {
                return;
            }
            let at = self.paste_point(ctx);
            match e {
                egui::Event::PasteImage(img) => {
                    self.paste_bitmap(&img, at);
                }
                egui::Event::Paste(t) => {
                    let files = picture_paths(&t);
                    if files.is_empty() {
                        self.info(S::PASTE_NOTHING);
                    } else {
                        self.place_images(&files, at);
                    }
                }
                _ => {}
            }
        }
    }

    /// A bitmap from the clipboard: written as `<document>_images/
    /// pasted-<hash>.png` (once per picture), then placed at `at`.
    pub fn paste_bitmap(&mut self, img: &egui::ColorImage, at: Point) -> bool {
        let [w, h] = img.size;
        // egui's colours are premultiplied, as the PNG writer expects.
        let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
        match kdraft_engine::commands_image::store_pasted(
            self.s.doc_path(),
            w as u32,
            h as u32,
            rgba,
        ) {
            Ok(file) => self.place_images(&[file], at),
            Err(e) => {
                self.error(format!("{}: {e}", S::PASTE_FAILED));
                false
            }
        }
    }

    /// Files dropped on the canvas: pictures are placed at the drop point
    /// (several side by side); anything else is opened as before.
    /// Returns whether the drop was taken as pictures.
    pub(crate) fn drop_pictures(&mut self, ctx: &egui::Context, files: &[PathBuf]) -> bool {
        if files.is_empty()
            || self.s.current_page().is_none()
            || !files
                .iter()
                .all(|f| kdraft_render::picture::is_picture_file(f))
        {
            return false;
        }
        let at = self.paste_point(ctx);
        self.place_images(files, at);
        true
    }

    // ------------------------------------------------------------ handles

    /// Corner handles of a selected picture.
    pub(crate) fn image_handles(&self, g: &kdraft_doc::Graphic) -> Vec<EditHandle> {
        let Some(b) = g.shape.bbox() else {
            return Vec::new();
        };
        crate::handles::corners(&b)
            .iter()
            .enumerate()
            .map(|(i, c)| EditHandle {
                item: g.id.clone(),
                kind: HandleKind::Corner(i),
                at: *c,
            })
            .collect()
    }

    /// The command for corner `k` of picture `g` dragged to `p`: the
    /// opposite corner stays; the aspect ratio is kept when locked, Shift
    /// toggles that for the drag.
    pub(crate) fn image_resize(
        &self,
        g: &kdraft_doc::Graphic,
        k: HandleKind,
        p: Point,
    ) -> Option<(&'static str, serde_json::Value)> {
        let GraphicShape::Image { keep_aspect, .. } = &g.shape else {
            return None;
        };
        let HandleKind::Corner(i) = k else {
            return None;
        };
        let b = g.shape.bbox()?;
        let opp = crate::handles::corners(&b)[(i + 2) % 4];
        let keep = *keep_aspect != self.shift_held;
        let (mut w, mut h) = ((p.x - opp.x).abs().max(0.5), (p.y - opp.y).abs().max(0.5));
        if keep {
            let r = b.width() / b.height();
            // The larger relative change wins.
            if w / b.width() > h / b.height() {
                h = w / r;
            } else {
                w = h * r;
            }
        }
        let sx = if p.x >= opp.x { 1.0 } else { -1.0 };
        let sy = if p.y >= opp.y { 1.0 } else { -1.0 };
        let c = Point::new(opp.x + sx * w / 2.0, opp.y + sy * h / 2.0);
        Some((
            "item.set_image",
            json!({ "ids": [g.id.0], "width": w, "height": h, "at": [c.x, c.y] }),
        ))
    }

    // ------------------------------------------------------------ inspector

    /// Inspector section of a picture: file, replace, size with the
    /// aspect lock, original size, what the file is.
    pub(crate) fn image_section(&mut self, ui: &mut egui::Ui, g: &kdraft_doc::Graphic) {
        let GraphicShape::Image {
            path,
            width,
            height,
            keep_aspect,
            ..
        } = &g.shape
        else {
            return;
        };
        if !self.section(ui, "image", S::IMAGE_SECTION) {
            return;
        }
        let id = g.id.0.clone();
        let file = self.s.pictures.resolve(path);
        let name = Path::new(path)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        ui.horizontal(|ui| {
            Self::label_row(ui, "File");
            ui.add(egui::Label::new(egui::RichText::new(&name).font(text::body())).truncate())
                .on_hover_text(file.display().to_string());
        });
        ui.horizontal(|ui| {
            Self::label_row(ui, "");
            if w::button(ui, None, S::IMAGE_REPLACE, false, true)
                .on_hover_text("Choose another picture file (the width stays)")
                .clicked()
            {
                self.replace_image = Some(g.id.clone());
                self.ask(crate::dialogs::DialogKind::ImageReplace);
            }
            if w::button(ui, None, S::IMAGE_ORIGINAL, false, true)
                .on_hover_text(
                    "The picture's own size (pixels at its density, SVG at 96 units per inch)",
                )
                .clicked()
            {
                self.cmd("item.set_image", json!({ "ids": [id], "original": true }));
            }
        });
        let (wd, ht, keep) = (*width, *height, *keep_aspect);
        ui.horizontal(|ui| {
            // No unit in the fields: three decimals would run into it.
            Self::label_row(ui, "Size, mm");
            self.num(
                ui,
                "img-w",
                Lead::Letter("W"),
                Some(wd),
                "",
                (1.0, 0.1),
                80.0,
                "item.set_image",
                &|x| json!({ "width": x.max(0.1) }),
            );
            self.num(
                ui,
                "img-h",
                Lead::Letter("H"),
                Some(ht),
                "",
                (1.0, 0.1),
                80.0,
                "item.set_image",
                &|x| json!({ "height": x.max(0.1) }),
            );
            let icon = if keep {
                crate::icons::Icon::Lock
            } else {
                crate::icons::Icon::Unlock
            };
            let tip = if keep {
                S::IMAGE_ASPECT_LOCKED
            } else {
                S::IMAGE_ASPECT_FREE
            };
            if w::icon_button(ui, icon, tip, None, true, keep).clicked() {
                self.cmd(
                    "item.set_image",
                    json!({ "ids": [id], "keep_aspect": !keep }),
                );
            }
        });
        let info = self.s.pictures.info(path);
        let line = match &info {
            Ok(i) => i.describe.clone(),
            Err(e) => format!("{}: {e}", S::IMAGE_UNREADABLE),
        };
        let colour = if info.is_ok() {
            self.tokens().text_secondary
        } else {
            self.tokens().warning
        };
        ui.label(egui::RichText::new(line).font(text::small()).color(colour));
    }

    /// The picture's frame where it is not drawn yet (a placeholder
    /// outline while the worker reads a large file) is the worker's job;
    /// here: a dashed outline of the pending pictures at the pointer.
    pub(crate) fn image_preview(
        &self,
        painter: &egui::Painter,
        at: Point,
        sp: &dyn Fn(Point) -> egui::Pos2,
    ) {
        if self.tool.kind != ToolKind::Image {
            return;
        }
        let sizes = &self.pending_sizes;
        let gap = 5.0;
        let total: f64 =
            sizes.iter().map(|s| s.0).sum::<f64>() + gap * sizes.len().saturating_sub(1) as f64;
        let mut x = at.x - total / 2.0;
        let stroke = egui::Stroke::new(1.0, self.tokens().accent);
        for &(w, h) in sizes {
            let b = BBox {
                min: Point::new(x, at.y - h / 2.0),
                max: Point::new(x + w, at.y + h / 2.0),
            };
            let r = egui::Rect::from_min_max(sp(b.min), sp(b.max));
            painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
            x += w + gap;
        }
    }
}

/// The items list name of a picture: "Image logo.png".
pub fn item_name(g: &kdraft_doc::Graphic) -> Option<String> {
    match &g.shape {
        GraphicShape::Image { path, .. } => Some(format!(
            "Image {}",
            path.rsplit(['/', '\\']).next().unwrap_or(path)
        )),
        _ => None,
    }
}

/// Whether `it` is a picture.
pub fn is_image(it: &Item) -> bool {
    matches!(it, Item::Graphic(g) if matches!(g.shape, GraphicShape::Image { .. }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_text_names_picture_files() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a b.png");
        std::fs::write(&a, b"x").unwrap();
        let txt = t.path().join("n.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert_eq!(picture_paths(&a.to_string_lossy()), vec![a.clone()]);
        let uri = format!("file://{}", a.to_string_lossy().replace(' ', "%20"));
        assert_eq!(picture_paths(&uri), vec![a.clone()]);
        assert!(picture_paths(&txt.to_string_lossy()).is_empty());
        assert!(picture_paths("hello").is_empty());
        assert!(picture_paths("relative.png").is_empty());
    }
}
