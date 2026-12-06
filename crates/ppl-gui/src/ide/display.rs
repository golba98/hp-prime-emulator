//! 320×240 GROB framebuffer display container.
//!
//! At whole-pixel scales the texture is sampled nearest-neighbour. At
//! fractional scales a "sharp bilinear" copy is used instead: the frame is
//! first enlarged by a whole factor on the CPU, then filtered, so every LCD
//! pixel keeps a crisp, uniform size without shimmering.

use super::{IdeAppState, IdePanel};
use crate::theme::ACCENT_BLUE;
use egui::emath::GuiRounding as _;
use egui::{Color32, ColorImage, Rect, Stroke, StrokeKind, TextureOptions, Vec2};
use ppl_graphics::Grob;

/// Container hosting the 320×240 calculator screen.
pub struct CalculatorDisplay {
    pub texture: Option<egui::TextureHandle>,
    pub last_generation: u64,
    pub smooth: bool,
    /// Screen rect in window coordinates, for touch mapping.
    pub last_display_rect: Rect,
    /// The last frame, kept to build the sharp-bilinear copy on demand.
    source: Option<ColorImage>,
    /// Whole-factor enlargement used at fractional scales.
    sharp: Option<SharpTexture>,
    /// Counts stored frames. A frame can be drawn again under the same
    /// generation (after a font change), so the generation cannot tell
    /// whether the enlarged copy is current.
    revision: u64,
}

struct SharpTexture {
    texture: egui::TextureHandle,
    factor: usize,
    revision: u64,
}

/// Largest CPU enlargement factor for the sharp-bilinear path.
const MAX_SHARP_FACTOR: usize = 6;

impl Default for CalculatorDisplay {
    fn default() -> Self {
        Self {
            texture: None,
            last_generation: 0,
            smooth: false,
            last_display_rect: Rect::NOTHING,
            source: None,
            sharp: None,
            revision: 0,
        }
    }
}

impl std::fmt::Debug for CalculatorDisplay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CalculatorDisplay")
            .field("has_texture", &self.texture.is_some())
            .field("last_generation", &self.last_generation)
            .field("sharp_factor", &self.sharp.as_ref().map(|s| s.factor))
            .finish()
    }
}

impl CalculatorDisplay {
    pub fn new() -> Self {
        Self::default()
    }

    /// Translates an egui window point into emulated 320×240 framebuffer coordinates.
    pub fn project_pointer_pos(&self, pos: egui::Pos2) -> Option<ppl_vm::host::Touch> {
        let rect = self.last_display_rect;
        if !rect.contains(pos) || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return None;
        }
        let fb_x = (((pos.x - rect.min.x) as f64 * crate::scaler::LOGICAL_WIDTH as f64)
            / rect.width() as f64)
            .floor() as i64;
        let fb_y = (((pos.y - rect.min.y) as f64 * crate::scaler::LOGICAL_HEIGHT as f64)
            / rect.height() as f64)
            .floor() as i64;
        Some(ppl_vm::host::Touch {
            x: fb_x.clamp(0, crate::scaler::LOGICAL_WIDTH as i64 - 1),
            y: fb_y.clamp(0, crate::scaler::LOGICAL_HEIGHT as i64 - 1),
        })
    }

    /// Updates the texture from a 320×240 Grob framebuffer.
    pub fn update_from_grob(&mut self, ctx: &egui::Context, grob: &Grob, generation: u64) {
        if self.last_generation == generation && self.texture.is_some() {
            return;
        }

        let width = grob.width();
        let height = grob.height();
        let mut pixels = Vec::with_capacity(width * height);

        for &p in grob.pixels() {
            let (r, g, b) = ppl_graphics::channels(p);
            pixels.push(Color32::from_rgb(r, g, b));
        }

        let image = ColorImage::new([width, height], pixels);
        self.source = Some(image.clone());
        self.revision = self.revision.wrapping_add(1);

        let options = self.texture_options();
        if let Some(tex) = &mut self.texture {
            tex.set(image, options);
        } else {
            self.texture = Some(ctx.load_texture("calc_screen", image, self.texture_options()));
        }

        self.last_generation = generation;
    }
}

impl CalculatorDisplay {
    fn texture_options(&self) -> TextureOptions {
        if self.smooth {
            TextureOptions::LINEAR
        } else {
            TextureOptions::NEAREST
        }
    }
    pub fn set_smooth(&mut self, smooth: bool) {
        if self.smooth != smooth {
            self.smooth = smooth;
            self.last_generation = u64::MAX;
        }
    }
    /// Firmware pixels are 0x00RRGGBB, not the packed physical USB format.
    pub fn update_xrgb(&mut self, ctx: &egui::Context, pixels: &[u32], generation: u64) {
        if pixels.len() != 320 * 240
            || (self.last_generation != u64::MAX
                && self.last_generation >= generation
                && self.texture.is_some())
        {
            return;
        }
        let image = ColorImage::new(
            [320, 240],
            pixels
                .iter()
                .map(|p| Color32::from_rgb((p >> 16) as u8, (p >> 8) as u8, *p as u8))
                .collect(),
        );
        self.source = Some(image.clone());
        self.revision = self.revision.wrapping_add(1);
        let options = self.texture_options();
        if let Some(tex) = &mut self.texture {
            tex.set(image, options);
        } else {
            self.texture = Some(ctx.load_texture("calc_screen", image, options));
        }
        self.last_generation = generation;
    }
    pub fn paint_at(&mut self, ui: &mut egui::Ui, state: &mut IdeAppState, rect: Rect) {
        self.last_display_rect = rect;
        state.display_scale = rect.width() / 320.0;
        let response = ui.interact(
            rect,
            ui.id().with("lcd_touch"),
            egui::Sense::click_and_drag(),
        );
        if response.is_pointer_button_down_on() {
            state.calc_input_focus = true;
            ui.ctx().memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
        let physical = rect.width() / 320.0 * ui.ctx().pixels_per_point();
        if let Some(texture) = self.lcd_texture(ui.ctx(), physical) {
            ui.painter().image(
                texture,
                rect,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        if state.firmware_backend {
            self.paint_session_state(ui, state, rect);
        }
        if state.calc_input_focus {
            ui.painter().rect_stroke(
                rect.expand(1.0),
                1.0,
                Stroke::new(1.5_f32, ACCENT_BLUE.gamma_multiply(0.7)),
                StrokeKind::Outside,
            );
        }
    }

    /// The texture to draw at `physical` device pixels per LCD pixel, or
    /// `None` while the screen is cleared.
    fn lcd_texture(&mut self, ctx: &egui::Context, physical: f32) -> Option<egui::TextureId> {
        // The screen is cleared by dropping `texture`: the kept frame and
        // its enlarged copy go with it, or the old screen would stay up at
        // fractional scales.
        if self.texture.is_none() {
            self.source = None;
            self.sharp = None;
        }
        match sharp_factor(physical, self.smooth) {
            Some(factor) => self.sharp_texture(ctx, factor),
            None => self.texture.as_ref().map(|t| t.id()),
        }
    }

    /// The enlarged copy for the current frame, rebuilt when stale.
    fn sharp_texture(&mut self, ctx: &egui::Context, factor: usize) -> Option<egui::TextureId> {
        let source = self.source.as_ref()?;
        let fresh = self
            .sharp
            .as_ref()
            .is_some_and(|s| s.factor == factor && s.revision == self.revision);
        if !fresh {
            let image = upscale_nearest(source, factor);
            match &mut self.sharp {
                Some(sharp) => {
                    sharp.texture.set(image, TextureOptions::LINEAR);
                    sharp.factor = factor;
                    sharp.revision = self.revision;
                }
                None => {
                    self.sharp = Some(SharpTexture {
                        texture: ctx.load_texture(
                            "calc_screen_sharp",
                            image,
                            TextureOptions::LINEAR,
                        ),
                        factor,
                        revision: self.revision,
                    });
                }
            }
        }
        self.sharp.as_ref().map(|s| s.texture.id())
    }
}
impl CalculatorDisplay {
    /// The session's state over the LCD when the firmware is not showing
    /// its own screen. Only host text: never an imitation firmware screen.
    fn paint_session_state(&self, ui: &egui::Ui, state: &IdeAppState, rect: Rect) {
        use super::FirmwareSession as S;
        let text = match &state.firmware_session {
            S::Ready | S::Running | S::Stopping => return,
            // The LCD panel is off while the G1 sleeps.
            S::Sleeping => {
                ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
                "Off — press ON to wake".to_string()
            }
            S::Booting if self.texture.is_some() => return,
            S::Booting => "Booting the G1 firmware…".to_string(),
            S::Off => "Calculator off — Start to switch on".to_string(),
            S::Failed(m) => format!("Firmware session failed\n{m}"),
            S::Unavailable(m) => format!("G1 firmware unavailable\n{m}"),
        };
        let painter = ui.painter();
        if self.texture.is_some() && state.firmware_session != S::Sleeping {
            painter.rect_filled(rect, 0.0, Color32::from_black_alpha(170));
        }
        let font = egui::FontId::proportional((12.0 * rect.width() / 320.0).clamp(9.0, 20.0));
        let galley = painter.layout(
            text,
            font,
            super::calculator::session_color(&state.firmware_session),
            rect.width() * 0.9,
        );
        painter.galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
    }
}
/// The CPU enlargement for drawing at `physical` device pixels per LCD
/// pixel: `None` when nearest sampling is already exact (whole multiples),
/// or when the user chose smooth scaling.
pub fn sharp_factor(physical: f32, smooth: bool) -> Option<usize> {
    if smooth || !physical.is_finite() || physical <= 0.0 {
        return None;
    }
    if (physical - physical.round()).abs() < 1e-3 {
        return None;
    }
    Some((physical.ceil() as usize).clamp(2, MAX_SHARP_FACTOR))
}

/// Enlarges an image by a whole factor with nearest sampling.
pub fn upscale_nearest(src: &ColorImage, factor: usize) -> ColorImage {
    let factor = factor.max(1);
    let [w, h] = src.size;
    let row_len = w * factor;
    let mut pixels = Vec::with_capacity(row_len * h * factor);
    if w > 0 {
        // Widen each row once, then copy it: cheap even in debug builds,
        // where a per-pixel loop over the enlarged frame costs milliseconds.
        for row in src.pixels.chunks_exact(w).take(h) {
            let start = pixels.len();
            for &pixel in row {
                pixels.extend(std::iter::repeat_n(pixel, factor));
            }
            for _ in 1..factor {
                pixels.extend_from_within(start..start + row_len);
            }
        }
    }
    ColorImage::new([w * factor, h * factor], pixels)
}

/// The largest whole-number LCD scale (in physical pixels) that fits, as a
/// size in points; `None` below 1× or with smooth scaling.
pub fn pixel_perfect_size(available: Vec2, pixels_per_point: f32, smooth: bool) -> Option<Vec2> {
    if smooth || pixels_per_point <= 0.0 {
        return None;
    }
    let fit = (available.x / 320.0).min(available.y / 240.0) * pixels_per_point;
    let whole = fit.floor();
    (whole >= 1.0).then(|| Vec2::new(320.0, 240.0) * whole / pixels_per_point)
}
impl IdePanel for CalculatorDisplay {
    fn render(&mut self, ui: &mut egui::Ui, state: &mut IdeAppState) {
        let available = ui.available_size();
        let width = available.x.min(available.y * 4.0 / 3.0).max(1.0);
        let center = ui.available_rect_before_wrap().center();
        let rect = if let Some(size) =
            pixel_perfect_size(available, ui.ctx().pixels_per_point(), state.smooth_display)
        {
            let min = (center - size / 2.0).round_to_pixels(ui.pixels_per_point());
            Rect::from_min_size(min, size)
        } else {
            Rect::from_center_size(center, Vec2::new(width, width * 0.75))
        };
        self.paint_at(ui, state, rect);
        ui.allocate_space(available);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_perfect_screen_uses_whole_physical_multiples() {
        for ppp in [1.0, 1.5, 2.0] {
            for available in [Vec2::new(700.0, 600.0), Vec2::new(321.0, 241.0)] {
                let size = pixel_perfect_size(available, ppp, false).unwrap();
                let k = size.x * ppp / 320.0;
                assert!((k - k.round()).abs() < 1e-4, "{ppp} {available:?} {k}");
                assert!((size.x / size.y - 4.0 / 3.0).abs() < 1e-4);
                assert!(size.x <= available.x + 1e-3 && size.y <= available.y + 1e-3);
            }
        }
        assert_eq!(
            pixel_perfect_size(Vec2::new(200.0, 150.0), 1.0, false),
            None
        );
        assert_eq!(pixel_perfect_size(Vec2::new(900.0, 900.0), 1.0, true), None);
    }

    #[test]
    fn pixel_perfect_screen_places_its_texture_on_physical_pixel_boundaries() {
        let ctx = egui::Context::default();
        let mut display = CalculatorDisplay::new();
        let mut state = IdeAppState::default();
        let view = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(601.0, 481.0));
        let input = egui::RawInput {
            screen_rect: Some(view),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| display.render(ui, &mut state));
        });
        let lcd = display.last_display_rect;
        assert_eq!(lcd.size(), Vec2::new(320.0, 240.0));
        assert_eq!(lcd.min.x.fract(), 0.0);
        assert_eq!(lcd.min.y.fract(), 0.0);
    }

    #[test]
    fn clearing_the_screen_also_drops_the_enlarged_copy() {
        let ctx = egui::Context::default();
        let mut display = CalculatorDisplay::new();
        let grob = Grob::screen();
        display.update_from_grob(&ctx, &grob, 5);
        // 1.37 device pixels per LCD pixel: the enlarged copy is drawn.
        assert!(display.lcd_texture(&ctx, 1.37).is_some());
        let built = display.sharp.as_ref().unwrap().revision;
        // The same generation drawn again (a font change drops the texture
        // to force it) replaces the copy.
        display.texture = None;
        display.update_from_grob(&ctx, &grob, 5);
        assert!(display.lcd_texture(&ctx, 1.37).is_some());
        assert_ne!(display.sharp.as_ref().unwrap().revision, built);
        // A cleared screen shows nothing at any scale.
        display.texture = None;
        assert!(display.lcd_texture(&ctx, 1.37).is_none());
        assert!(display.lcd_texture(&ctx, 2.0).is_none());
        assert!(display.source.is_none() && display.sharp.is_none());
    }

    #[test]
    fn sharp_path_only_for_fractional_unsmoothed_scales() {
        assert_eq!(sharp_factor(2.0, false), None);
        assert_eq!(sharp_factor(1.0, false), None);
        assert_eq!(sharp_factor(1.37, false), Some(2));
        assert_eq!(sharp_factor(2.5, false), Some(3));
        assert_eq!(sharp_factor(0.7, false), Some(2));
        assert_eq!(sharp_factor(9.4, false), Some(MAX_SHARP_FACTOR));
        assert_eq!(sharp_factor(1.37, true), None);
    }

    #[test]
    fn upscale_repeats_each_pixel_in_a_block() {
        let src = ColorImage::new([2, 1], vec![Color32::RED, Color32::BLUE]);
        let big = upscale_nearest(&src, 3);
        assert_eq!(big.size, [6, 3]);
        for y in 0..3 {
            for x in 0..6 {
                let want = if x < 3 { Color32::RED } else { Color32::BLUE };
                assert_eq!(big.pixels[y * 6 + x], want);
            }
        }
    }

    #[test]
    fn touch_projection_holds_at_fractional_and_whole_scales() {
        let mut display = CalculatorDisplay::new();
        for scale in [0.8_f32, 1.0, 1.37, 2.0, 3.0] {
            let min = egui::pos2(13.0, 57.0);
            display.last_display_rect = Rect::from_min_size(min, Vec2::new(320.0, 240.0) * scale);
            for (x, y) in [(0, 0), (319, 239), (160, 120), (100, 50)] {
                // The centre of firmware pixel (x, y) on screen.
                let pos = min + Vec2::new(x as f32 + 0.5, y as f32 + 0.5) * scale;
                let t = display.project_pointer_pos(pos).unwrap();
                assert_eq!((t.x, t.y), (x, y), "scale {scale}");
            }
        }
    }

    #[test]
    fn test_project_pointer_pos_bounds_and_flooring() {
        let mut display = CalculatorDisplay::new();
        display.last_display_rect =
            Rect::from_min_max(egui::pos2(100.0, 50.0), egui::pos2(420.0, 290.0)); // 320×240

        // Center
        let touch = display
            .project_pointer_pos(egui::pos2(260.0, 170.0))
            .unwrap();
        assert_eq!(touch.x, 160);
        assert_eq!(touch.y, 120);

        // Top-left
        let touch = display
            .project_pointer_pos(egui::pos2(100.0, 50.0))
            .unwrap();
        assert_eq!(touch.x, 0);
        assert_eq!(touch.y, 0);

        // Subpixel flooring: 100.9 offset -> floor is 0
        let touch = display
            .project_pointer_pos(egui::pos2(100.9, 50.9))
            .unwrap();
        assert_eq!(touch.x, 0);
        assert_eq!(touch.y, 0);

        // Bottom-right inside bounds
        let touch = display
            .project_pointer_pos(egui::pos2(419.9, 289.9))
            .unwrap();
        assert_eq!(touch.x, 319);
        assert_eq!(touch.y, 239);

        // Outside rect -> None
        assert!(
            display
                .project_pointer_pos(egui::pos2(50.0, 50.0))
                .is_none()
        );
        assert!(
            display
                .project_pointer_pos(egui::pos2(500.0, 200.0))
                .is_none()
        );
    }

    #[test]
    fn test_update_xrgb_monotonic_generation() {
        let ctx = egui::Context::default();
        let mut display = CalculatorDisplay::new();
        let pixels1 = vec![0x00FF0000; 320 * 240]; // Red
        display.update_xrgb(&ctx, &pixels1, 10);
        assert_eq!(display.last_generation, 10);
        assert!(display.texture.is_some());

        // Stale frame (generation 5 < 10) must be dropped
        let pixels_old = vec![0x0000FF00; 320 * 240];
        display.update_xrgb(&ctx, &pixels_old, 5);
        assert_eq!(display.last_generation, 10);

        // Same generation (10 == 10) must be skipped (no redundant texture updates)
        display.update_xrgb(&ctx, &pixels_old, 10);
        assert_eq!(display.last_generation, 10);

        // Newer generation (15 > 10) is accepted
        let pixels_new = vec![0x000000FF; 320 * 240];
        display.update_xrgb(&ctx, &pixels_new, 15);
        assert_eq!(display.last_generation, 15);

        // Reset sentinel u64::MAX (used on backend switch) allows any subsequent generation
        display.last_generation = u64::MAX;
        display.update_xrgb(&ctx, &pixels1, 2);
        assert_eq!(display.last_generation, 2);
    }
}
