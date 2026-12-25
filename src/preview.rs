use cosmic_text::{Attrs, Buffer, Color, FontSystem, Metrics, Shaping, SwashCache, fontdb};
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions, Vec2};

use crate::subtitle::{self, Edits};

pub struct Preview {
    cues: Vec<String>,
    ass: bool,
    selected: usize,
    renderer: Renderer,
    pub edits: Edits,
    cached: Option<(PreviewKey, [TextureHandle; 2])>,
}

#[derive(PartialEq, Eq)]
struct PreviewKey {
    cue: usize,
    edits: Edits,
    width: u32,
    scale: u32,
}

impl Preview {
    pub fn new(cues: Vec<String>, ass: bool, edits: Edits) -> Self {
        Self {
            selected: rand::random_range(0..cues.len()),
            cues,
            ass,
            edits,
            renderer: Renderer::new(),
            cached: None,
        }
    }

    pub fn multiple(&self) -> bool {
        self.cues.len() > 1
    }

    pub fn another(&mut self) {
        if self.multiple() {
            self.selected =
                (self.selected + rand::random_range(1..self.cues.len())) % self.cues.len();
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, background: Color32) {
        let stacked = ui.available_width() < 470.0;
        let column = if stacked {
            ui.available_width()
        } else {
            (ui.available_width() - ui.spacing().item_spacing.x) / 2.0
        };
        let width = (column - 24.0).max(1.0);
        let scale = ui.ctx().pixels_per_point().clamp(1.0, 3.0);
        let key = PreviewKey {
            cue: self.selected,
            edits: self.edits,
            width: (width * scale) as u32,
            scale: scale.to_bits(),
        };
        if self.cached.as_ref().is_none_or(|(old, _)| *old != key) {
            let cue = &self.cues[self.selected];
            let raw = subtitle::plain_text(cue, self.ass);
            let new =
                subtitle::plain_text(&subtitle::edit_cue(cue, self.ass, self.edits), self.ass);
            let textures = [
                self.renderer
                    .texture(ui.ctx(), &raw, key.width, scale, "original cue"),
                self.renderer
                    .texture(ui.ctx(), &new, key.width, scale, "edited cue"),
            ];
            self.cached = Some((key, textures));
        }
        if let Some((_, [original, edited])) = &self.cached {
            let render = |ui: &mut egui::Ui, title, texture: &TextureHandle| {
                egui::Frame::new()
                    .fill(background)
                    .corner_radius(6)
                    .inner_margin(12)
                    .show(ui, |ui| {
                        ui.set_min_width(width);
                        ui.strong(title);
                        ui.image((
                            texture.id(),
                            Vec2::new(width, texture.size()[1] as f32 / scale),
                        ));
                    });
            };
            if stacked {
                render(ui, "Original", original);
                render(ui, "Edited", edited);
            } else {
                ui.columns(2, |columns| {
                    render(&mut columns[0], "Original", original);
                    render(&mut columns[1], "Edited", edited);
                });
            }
        }
    }
}

struct Renderer {
    fonts: FontSystem,
    cache: SwashCache,
}

impl Renderer {
    fn new() -> Self {
        let mut db = fontdb::Database::new();
        db.load_font_data(include_bytes!("../assets/fonts/Vazirmatn-Regular.ttf").to_vec());
        db.set_sans_serif_family("Vazirmatn");
        Self {
            fonts: FontSystem::new_with_locale_and_db("fa".to_owned(), db),
            cache: SwashCache::new(),
        }
    }

    fn layout(&mut self, text: &str, width: f32, scale: f32) -> Buffer {
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(21.0 * scale, 31.0 * scale));
        let mut buffer_mut = buffer.borrow_with(&mut self.fonts);
        buffer_mut.set_size(Some(width), None);
        buffer_mut.set_text(
            text.trim_end_matches(['\r', '\n']),
            &Attrs::new(),
            Shaping::Advanced,
            None,
        );
        buffer_mut.shape_until_scroll(false);
        buffer
    }

    fn texture(
        &mut self,
        ctx: &egui::Context,
        text: &str,
        width: u32,
        scale: f32,
        name: &str,
    ) -> TextureHandle {
        let buffer = self.layout(text, width as f32, scale);
        let height = buffer
            .layout_runs()
            .map(|run| run.line_top + run.line_height)
            .last()
            .unwrap_or_default()
            .clamp(82.0 * scale, 155.0 * scale)
            .ceil() as usize;
        let width = width as usize;
        let mut image = ColorImage::filled([width, height], Color32::TRANSPARENT);
        buffer.draw(
            &mut self.fonts,
            &mut self.cache,
            Color::rgb(237, 241, 248),
            |x, y, w, h, color| {
                let [r, g, b, a] = color.as_rgba();
                for row in y..y + h as i32 {
                    for col in x..x + w as i32 {
                        if row >= 0 && col >= 0 && (row as usize) < height && (col as usize) < width
                        {
                            image.pixels[row as usize * width + col as usize] =
                                Color32::from_rgba_unmultiplied(r, g, b, a);
                        }
                    }
                }
            },
        );
        ctx.load_texture(name, image, TextureOptions::LINEAR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subtitle::Direction;

    #[test]
    fn shaped_preview_changes_paragraph_direction_for_the_same_cue() {
        let sample = "Episode 4: سلام!";
        let mut renderer = Renderer::new();
        let original = renderer.layout(sample, 300.0, 1.0);
        let edited = renderer.layout(
            &subtitle::edit_cue(
                sample,
                false,
                Edits {
                    direction: Direction::Rtl,
                    ..Edits::default()
                },
            ),
            300.0,
            1.0,
        );
        let original = original.layout_runs().next().unwrap();
        let edited = edited.layout_runs().next().unwrap();
        assert!(!original.rtl);
        assert!(edited.rtl);
        assert!(
            edited
                .glyphs
                .iter()
                .any(|glyph| glyph.end - glyph.start > 1 && glyph.glyph_id != 0)
        );
    }
}
