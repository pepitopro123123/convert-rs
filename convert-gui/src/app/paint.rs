//! Immediate-mode painting for the ConvertRS desktop UI.
//!
//! Everything is drawn with plain `Painter` calls in window coordinates; the only real
//! egui widgets are the two `TextEdit`s (search and output folder), placed at the end
//! of the frame. Hit regions and scroll regions are collected while painting and
//! consumed by the input logic in `app.rs`.

use super::*;
use crate::icon::{self, Icon};
use crate::theme::{self, Palette, Weight};
use crate::widgets;
use convert_core::formats::FormatCategory;
use eframe::egui::epaint::text::{LayoutJob, TextFormat};
use eframe::egui::{
    Align, Align2, Color32, FontId, Id, LayerId, Order, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use std::sync::Arc;

const FOOTER_H: f32 = 28.0;
const HEADER_H: f32 = 56.0;
const BAR_H: f32 = 69.9;
const PANEL_W: f32 = 320.0;
const LOGO_NAME: &str = icon::BRAND_NAME;

// ---------------------------------------------------------------------------
// Small shared helpers
// ---------------------------------------------------------------------------

fn white(alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

fn black(alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(0, 0, 0, (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

fn with_opacity(color: Color32, opacity: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        (color.a() as f32 * opacity.clamp(0.0, 1.0)).round() as u8,
    )
}

fn hovered(pointer: Option<Pos2>, clip: Rect, rect: Rect) -> bool {
    pointer.map_or(false, |pos| rect.contains(pos) && clip.contains(pos))
}

fn logo_name_galley(painter: &Painter, color: Color32) -> Arc<egui::Galley> {
    let format = widgets::fmt_ls(
        theme::font(Weight::ExtraBold, 19.2),
        color,
        -0.02 * 19.2,
        None,
    );
    painter.layout_job(LayoutJob::single_section(LOGO_NAME.to_owned(), format))
}

/// Width of a logo row (`size` icon + gap + optional name).
fn logo_width(painter: &Painter, size: f32, show_name: bool, p: &Palette) -> f32 {
    if show_name {
        size + 9.6 + logo_name_galley(painter, p.text_primary).size().x
    } else {
        size
    }
}

/// Offset of a point along one line of text with explicit line height.
fn line_height_of(font: &FontId, format: &TextFormat) -> f32 {
    format.line_height.unwrap_or_else(|| font.size * 1.2)
}

struct RowInfo {
    id: String,
    ext: String,
    name: String,
    category: FormatCategory,
}

// ---------------------------------------------------------------------------
// Frame + overlays
// ---------------------------------------------------------------------------

impl ConvertApp {
    pub(super) fn paint(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        self.ensure_theme(ctx);
        self.hits.clear();
        self.scroll_regions.clear();
        self.search_edit_rect = Rect::NOTHING;
        self.output_edit_rect = Rect::NOTHING;

        let p = self.palette;
        let full = ui.max_rect();
        let painter = ui.painter().clone();
        painter.rect_filled(full, 0.0, p.bg_page);

        let footer_rect = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOTER_H), full.max);
        let body = Rect::from_min_max(full.min, pos2(full.right(), footer_rect.top()));
        let popup_open = self.popup.is_some();

        match self.view {
            View::Upload => {
                let pointer = if popup_open { None } else { self.pointer };
                self.paint_upload_page(ui, ctx, &painter, body, pointer);
            }
            View::Pick => {
                let pointer = if popup_open { None } else { self.pointer };
                self.paint_pick_page(ui, ctx, &painter, full, body, pointer);
            }
        }

        // TextEdits are real egui widgets placed after the manual painting so their
        // text/caret stay crisp on top of everything painted above.
        self.place_edits(ui, ctx);

        let pointer = if popup_open { None } else { self.pointer };
        self.paint_footer(&painter, footer_rect, pointer, &p);

        if let Some(kind) = self.popup {
            self.paint_popup(ui, ctx, &painter, full, kind, &p);
        }

        if self.dragging && self.run.is_none() && self.popup.is_none() {
            self.paint_drop_overlay(&painter, full, &p);
        }
    }

    fn place_edits(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if self.popup.is_some() {
            return;
        }
        let p = self.palette;
        if self.view == View::Pick && self.run.is_none() {
            let rect = self.search_edit_rect;
            if rect.width() > 0.0 && rect.height() > 0.0 {
                let inner = Rect::from_min_max(
                    pos2(rect.left() + 38.4, rect.top()),
                    pos2((rect.right() - 35.2).max(rect.left() + 39.0), rect.bottom()),
                );
                let edit = egui::TextEdit::singleline(&mut self.search_input)
                    .id(Id::new(SEARCH_EDIT_ID))
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .font(theme::font(Weight::Regular, 14.0))
                    .text_color(p.text_primary)
                    .background_color(Color32::TRANSPARENT)
                    .vertical_align(Align::Center)
                    .desired_width(inner.width())
                    .min_size(inner.size());
                ui.put(inner, edit);
            }
            if self.panel_open {
                let rect = self.output_edit_rect;
                if rect.width() > 0.0 && rect.height() > 0.0 {
                    let inner = Rect::from_min_max(
                        pos2(rect.left() + 10.4, rect.top()),
                        pos2((rect.right() - 10.4).max(rect.left() + 11.0), rect.bottom()),
                    );
                    let edit = egui::TextEdit::singleline(&mut self.output_dir)
                        .id(Id::new(OUTPUT_EDIT_ID))
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::ZERO)
                        .font(theme::font(Weight::Regular, 13.6))
                        .text_color(p.text_primary)
                        .background_color(Color32::TRANSPARENT)
                        .vertical_align(Align::Center)
                        .desired_width(inner.width())
                        .min_size(inner.size());
                    ui.put(inner, edit);
                }
            }
        }
        let _ = ctx;
    }

    pub(super) fn paint_tooltip(&mut self, ctx: &egui::Context) {
        let top_hit = self
            .pointer
            .and_then(|pos| self.hits.iter().rev().find(|hit| hit.rect.contains(pos)));
        let top =
            top_hit.and_then(|hit| hit.tooltip.map(|text| (hit.action.clone(), hit.rect, text)));
        let Some((action, rect, text)) = top else {
            self.tooltip_hover = None;
            return;
        };
        if self.tooltip_hover.as_ref() != Some(&action) {
            self.tooltip_hover = Some(action);
            self.tooltip_since = self.time;
        }
        let elapsed = self.time - self.tooltip_since;
        if elapsed < 0.3 {
            ctx.request_repaint_after(Duration::from_secs_f64((0.3 - elapsed).max(0.0)));
            return;
        }
        let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("convert_tooltip")));
        let galley = painter.layout_no_wrap(
            text.to_owned(),
            theme::font(Weight::Regular, 12.0),
            Color32::WHITE,
        );
        let pad = vec2(9.0, 5.0);
        let size = galley.size() + pad * 2.0;
        let screen = ctx.content_rect();
        let min_x = screen.left() + 4.0;
        let max_x = (screen.right() - 4.0 - size.x).max(min_x);
        let x = (rect.center().x - size.x / 2.0).clamp(min_x, max_x);
        let mut y = rect.bottom() + 8.0;
        if y + size.y > screen.bottom() - 4.0 {
            y = rect.top() - 8.0 - size.y;
        }
        let tip = Rect::from_min_size(pos2(x, y), size);
        painter.rect_filled(
            tip,
            widgets::corner_radius(4.0),
            Color32::from_rgba_unmultiplied(51, 51, 51, 245),
        );
        painter.galley(tip.min + pad, galley, Color32::WHITE);
    }

    fn push_hit(&mut self, clip: Rect, rect: Rect, action: Action, tooltip: Option<&'static str>) {
        let clipped = rect.intersect(clip);
        if clipped.width() <= 0.0 || clipped.height() <= 0.0 {
            return;
        }
        self.hits.push(Hit {
            rect: clipped,
            action,
            tooltip,
        });
    }

    // -- footer ---------------------------------------------------------------

    fn paint_footer(&mut self, painter: &Painter, rect: Rect, pointer: Option<Pos2>, p: &Palette) {
        painter.rect_filled(rect, 0.0, p.bg_section);
        let cy = rect.center().y;
        widgets::text(
            painter,
            pos2(rect.left() + 16.0, cy),
            Align2::LEFT_CENTER,
            "\u{00a9} 2026, p2r3",
            theme::font(Weight::Regular, 12.0),
            p.text_muted,
        );
        let font = theme::font(Weight::Regular, 12.0);
        let probe = painter.layout_no_wrap("Source".to_owned(), font.clone(), p.text_muted);
        let gap = 4.8;
        let icon_size = 12.0;
        let total = icon_size + gap + probe.size().x;
        let start_x = rect.right() - 16.0 - total;
        let link = Rect::from_min_max(
            pos2(start_x, rect.top() + 1.0),
            pos2(rect.right() - 12.0, rect.bottom() - 1.0),
        );
        let hover = hovered(pointer, rect, link);
        let color = if hover {
            p.text_secondary
        } else {
            p.text_muted
        };
        let icon_rect = Rect::from_min_size(
            pos2(start_x, cy - icon_size / 2.0),
            vec2(icon_size, icon_size),
        );
        icon::paint_icon(painter, Icon::Github, icon_rect, color);
        let galley = painter.layout_no_wrap("Source".to_owned(), font, color);
        let text_pos = pos2(start_x + icon_size + gap, cy - galley.size().y / 2.0);
        painter.galley(text_pos, galley, color);
        self.hits.push(Hit {
            rect: link,
            action: Action::FooterSource,
            tooltip: None,
        });
    }

    // -- logo -----------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn paint_logo(
        &mut self,
        painter: &Painter,
        ctx: &egui::Context,
        top_left: Pos2,
        size: f32,
        show_name: bool,
        disabled: bool,
        action: Option<Action>,
        pointer: Option<Pos2>,
        clip: Rect,
        p: &Palette,
    ) -> Rect {
        let name_galley = if show_name {
            Some(logo_name_galley(painter, p.text_primary))
        } else {
            None
        };
        let name_size = name_galley.as_ref().map(|g| g.size()).unwrap_or(Vec2::ZERO);
        let gap = 9.6;
        let total_w = size + if show_name { gap + name_size.x } else { 0.0 };
        let total_h = size.max(name_size.y);
        let area = Rect::from_min_size(top_left, vec2(total_w, total_h));
        let is_hover = !disabled && hovered(pointer, clip, area);
        let hover_t = ctx.animate_value_with_time(
            Id::new("logo_hover"),
            if is_hover { 1.0 } else { 0.0 },
            0.4,
        );
        let mut rotation = -45.0_f32.to_radians() * hover_t;
        if let Some(start) = self.upload_logo_spin_start {
            let t = ((self.time - start) / 1.0).clamp(0.0, 1.0);
            if t < 1.0 {
                let eased = (1.0 - (1.0 - t).powi(3)) as f32;
                rotation += -720.0_f32.to_radians() * eased;
                ctx.request_repaint();
            } else {
                self.upload_logo_spin_start = None;
            }
        }
        let icon_rect = Rect::from_min_size(
            pos2(top_left.x, top_left.y + (total_h - size) / 2.0),
            vec2(size, size),
        );
        let icon_color = if disabled {
            with_opacity(icon::LOGO_ORANGE, 0.55)
        } else {
            icon::LOGO_ORANGE
        };
        icon::paint_logo(painter, icon_rect, icon_color, rotation);
        if let Some(galley) = name_galley {
            let color = if disabled {
                with_opacity(p.text_primary, 0.55)
            } else {
                p.text_primary
            };
            let name_x = top_left.x + size + gap;
            let name_y = top_left.y + (total_h - name_size.y) / 2.0;
            painter.galley(pos2(name_x, name_y), galley, color);
        }
        if let Some(action) = action {
            if !disabled {
                self.push_hit(clip, area, action, None);
            }
        }
        area
    }

    // -- icon button ------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn paint_icon_button(
        &mut self,
        painter: &Painter,
        rect: Rect,
        icon_id: Icon,
        action: Action,
        tooltip: Option<&'static str>,
        disabled: bool,
        active: bool,
        pointer: Option<Pos2>,
        clip: Rect,
        p: &Palette,
    ) {
        let is_hover = !disabled && !active && hovered(pointer, clip, rect);
        let (bg, border, color) = if disabled {
            (p.bg_card, p.btn_border, with_opacity(p.text_secondary, 0.4))
        } else if active {
            (
                theme::alpha(p.primary, 0.10),
                theme::alpha(p.primary, 0.30),
                p.primary,
            )
        } else if is_hover {
            (p.bg_section, p.border_secondary, p.text_primary)
        } else {
            (p.bg_card, p.btn_border, p.text_secondary)
        };
        widgets::fill_stroke(painter, rect, 10.0, bg, Stroke::new(1.0, border));
        let icon_rect = Rect::from_center_size(rect.center(), vec2(18.0, 18.0));
        icon::paint_icon(painter, icon_id, icon_rect, color);
        if !disabled {
            self.push_hit(clip, rect, action, tooltip);
        }
    }

    // -- header -----------------------------------------------------------------

    fn paint_header(
        &mut self,
        painter: &Painter,
        ctx: &egui::Context,
        full: Rect,
        p: &Palette,
        pointer: Option<Pos2>,
    ) {
        let rect = Rect::from_min_max(full.min, pos2(full.right(), full.top() + HEADER_H));
        let clip = rect;
        painter.rect_filled(rect, 0.0, p.bg_card);
        painter.rect_filled(
            Rect::from_min_max(pos2(rect.left(), rect.bottom() - 1.0), rect.max),
            0.0,
            p.border_primary,
        );

        let run_state = self.run.as_ref().map(|run| run.state);
        let logo_disabled = self.run.as_ref().map(Run::active).unwrap_or(false);
        let logo_y = rect.center().y - 12.0;
        self.paint_logo(
            painter,
            ctx,
            pos2(rect.left() + 20.0, logo_y),
            24.0,
            true,
            logo_disabled,
            Some(Action::HomeLogo),
            pointer,
            clip,
            p,
        );

        let btn = 36.0;
        let gap = 12.0;
        let right_x = rect.right() - 20.0 - btn;
        let left_x = right_x - gap - btn;
        let y = rect.center().y - btn / 2.0;

        self.paint_icon_button(
            painter,
            Rect::from_min_size(pos2(left_x, y), vec2(btn, btn)),
            Icon::Settings,
            Action::OpenSettingsPopup,
            Some("App settings"),
            false,
            false,
            pointer,
            clip,
            p,
        );

        let settings_disabled = self.run.is_some();
        let settings_active = self.panel_open && !settings_disabled;
        let settings_rect = Rect::from_min_size(pos2(right_x, y), vec2(btn, btn));
        self.paint_icon_button(
            painter,
            settings_rect,
            Icon::Sliders,
            Action::ToggleSettingsPanel,
            Some("Conversion settings"),
            settings_disabled,
            settings_active,
            pointer,
            clip,
            p,
        );

        let count = self.active_settings_count();
        if count > 0 {
            let text = count.to_string();
            let font = theme::font(Weight::Bold, 10.4);
            let galley = painter.layout_no_wrap(text, font, p.text_on_primary);
            let w = (galley.size().x + 8.0).max(16.0);
            let badge = Rect::from_min_size(
                pos2(settings_rect.right() - 5.0 - w, settings_rect.top() - 5.0),
                vec2(w, 16.0),
            );
            painter.rect_filled(badge, widgets::corner_radius(9.0), p.primary);
            let pos = pos2(
                badge.center().x - galley.size().x / 2.0,
                badge.center().y - galley.size().y / 2.0,
            );
            painter.galley(pos, galley, p.text_on_primary);
        }
        let _ = run_state;
    }

    // -- upload page ------------------------------------------------------------

    fn paint_upload_page(
        &mut self,
        _ui: &mut Ui,
        ctx: &egui::Context,
        painter: &Painter,
        body: Rect,
        pointer: Option<Pos2>,
    ) {
        let p = self.palette;
        let vw = body.width() / 100.0;
        let card_w = (body.width() * 0.70)
            .clamp(380.0, 520.0)
            .min(body.width() - 32.0);

        let header_pt = (3.0 * vw).clamp(24.0, 32.0);
        let header_pb = (2.0 * vw).clamp(16.0, 24.0);
        let logo_size = 36.0;
        let header_h = header_pt + logo_size + header_pb;

        let dz_pt = (5.0 * vw).clamp(32.0, 48.0);
        let dz_px = (4.0 * vw).clamp(24.0, 32.0);
        let icon_pad = (2.0 * vw).clamp(12.0, 16.0);
        let icon_size = (6.0 * vw).clamp(28.0, 36.0);
        let icon_wrap = icon_size + icon_pad * 2.0;
        let icon_mb = (2.0 * vw).clamp(14.0, 20.0);
        let cta_size = (2.0 * vw).clamp(14.0, 15.0);
        let hint_size = (1.8 * vw).clamp(12.0, 13.0);
        let hint_mt = (0.5 * vw).clamp(4.0, 6.0);
        let cta_h = cta_size * 1.3;
        let hint_h = hint_size * 1.4;
        let dz_h = dz_pt * 2.0 + icon_wrap + icon_mb + cta_h + hint_mt + hint_h + 4.0;

        let act_pt = (2.0 * vw).clamp(16.0, 24.0);
        let act_pb = (2.5 * vw).clamp(20.0, 28.0);
        let act_h = act_pt + 36.0 + act_pb;

        let card_h = 2.0 + header_h + dz_h + act_h;
        let card = Rect::from_min_size(
            pos2(
                body.center().x - card_w / 2.0,
                body.center().y - card_h / 2.0,
            ),
            vec2(card_w, card_h),
        );
        let clip = card;
        widgets::soft_shadow(painter, card, 16.0, 1.0, 2.0, 0.0, black(0.03));
        widgets::soft_shadow(painter, card, 16.0, 4.0, 12.0, 0.0, black(0.04));
        widgets::soft_shadow(painter, card, 16.0, 12.0, 32.0, 0.0, black(0.03));
        widgets::fill_stroke(
            painter,
            card,
            16.0,
            p.bg_card,
            Stroke::new(1.0, p.border_primary),
        );

        // Header logo (icon + name, centred).
        let lw = logo_width(painter, logo_size, true, &p);
        let logo_x = card.center().x - lw / 2.0;
        let logo_y = card.top() + 1.0 + header_pt;
        self.paint_logo(
            painter,
            ctx,
            pos2(logo_x, logo_y),
            logo_size,
            true,
            false,
            Some(Action::HomeLogo),
            pointer,
            clip,
            &p,
        );

        // Dropzone.
        let dz = Rect::from_min_size(
            pos2(card.left() + 1.0 + 20.0, card.top() + 1.0 + header_h),
            vec2(card_w - 2.0 - 40.0, dz_h),
        );
        let dz_hover = hovered(pointer, clip, dz);
        let dz_bg = if dz_hover {
            p.bg_card_alt_hover
        } else {
            p.bg_card_alt
        };
        let dz_border = if dz_hover {
            p.primary
        } else {
            p.border_primary
        };
        widgets::fill(painter, dz, 12.0, dz_bg);
        widgets::dashed_rounded_rect(painter, dz, 12.0, Stroke::new(2.0, dz_border), 7.0, 5.0);

        let scale_t = ctx.animate_value_with_time(
            Id::new("upload_icon_hover"),
            if dz_hover { 1.0 } else { 0.0 },
            0.24,
        );
        let scale = widgets::lerp(1.0, 1.08, scale_t);
        let circle_center = pos2(dz.center().x, dz.top() + dz_pt + icon_wrap / 2.0);
        let circle_r = icon_wrap / 2.0 * scale;
        let circle = Rect::from_center_size(circle_center, vec2(circle_r * 2.0, circle_r * 2.0));
        widgets::soft_shadow(painter, circle, circle_r, 1.0, 3.0, 0.0, black(0.04));
        widgets::soft_shadow(painter, circle, circle_r, 2.0, 8.0, 0.0, black(0.04));
        painter.circle_filled(circle_center, circle_r, p.bg_card);
        let icon_rect =
            Rect::from_center_size(circle_center, vec2(icon_size * scale, icon_size * scale));
        icon::paint_icon(painter, Icon::Upload, icon_rect, p.primary);

        let cta_top = dz.top() + dz_pt + icon_wrap + icon_mb;
        let cta_fmt = widgets::fmt_ls(
            theme::font(Weight::SemiBold, cta_size),
            p.primary,
            -0.01 * cta_size,
            Some(cta_h),
        );
        let cta = painter.layout_job(LayoutJob::single_section(
            "Click to select a file".to_owned(),
            cta_fmt,
        ));
        painter.galley(
            pos2(dz.center().x - cta.size().x / 2.0, cta_top),
            cta,
            p.primary,
        );

        let hint_top = cta_top + cta_h + hint_mt;
        let hint_fmt = widgets::fmt_ls(
            theme::font(Weight::Regular, hint_size),
            p.text_secondary,
            0.0,
            Some(hint_h),
        );
        let hint = painter.layout_job(LayoutJob::single_section(
            "or drag and drop".to_owned(),
            hint_fmt,
        ));
        painter.galley(
            pos2(dz.center().x - hint.size().x / 2.0, hint_top),
            hint,
            p.text_secondary,
        );
        self.push_hit(clip, dz, Action::UploadSelectFiles, None);

        // Action row: app settings, help, supported formats.
        let btn = 36.0;
        let gap = 12.0;
        let start_x = card.center().x - (btn * 3.0 + gap * 2.0) / 2.0;
        let y = card.top() + 1.0 + header_h + dz_h + act_pt;
        self.paint_icon_button(
            painter,
            Rect::from_min_size(pos2(start_x, y), vec2(btn, btn)),
            Icon::Settings,
            Action::OpenSettingsPopup,
            Some("App settings"),
            false,
            false,
            pointer,
            clip,
            &p,
        );
        self.paint_icon_button(
            painter,
            Rect::from_min_size(pos2(start_x + (btn + gap), y), vec2(btn, btn)),
            Icon::HelpCircle,
            Action::OpenHelpPopup,
            Some("Help & Info"),
            false,
            false,
            pointer,
            clip,
            &p,
        );
        self.paint_icon_button(
            painter,
            Rect::from_min_size(pos2(start_x + (btn + gap) * 2.0, y), vec2(btn, btn)),
            Icon::Files,
            Action::ViewFormats,
            Some("View supported formats"),
            false,
            false,
            pointer,
            clip,
            &p,
        );
    }
}

// ---------------------------------------------------------------------------
// Pick page: explorer, settings panel, action bar, run screen
// ---------------------------------------------------------------------------

fn category_chip(category: Category) -> (&'static str, Icon) {
    match category {
        Category::Image => ("Image", Icon::Image),
        Category::Vector => ("Vector", Icon::PenTool),
        Category::Video => ("Video", Icon::Video),
        Category::Audio => ("Audio", Icon::Music),
        Category::Text => ("Text", Icon::Text),
        Category::Data => ("Data", Icon::Braces),
        Category::Code => ("Code", Icon::Code),
        Category::Document => ("Document", Icon::FileText),
        Category::Spreadsheet => ("Spreadsheet", Icon::Sheet),
        Category::Presentation => ("Presentation", Icon::Presentation),
        Category::Archive => ("Archive", Icon::Archive),
        Category::Font => ("Font", Icon::Type),
        Category::Model => ("3D Model", Icon::Box),
        Category::Database => ("Database", Icon::Database),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnKind {
    Default,
    Primary,
}

fn styled_button_font() -> FontId {
    theme::font(Weight::SemiBold, 12.8)
}

/// Outer size of a `.styled-button` (padding 8.8x13.6, 1px border, 12.8px text).
fn styled_button_size(painter: &Painter, label: &str, icon: Option<Icon>, p: &Palette) -> Vec2 {
    let text = painter.layout_no_wrap(label.to_owned(), styled_button_font(), p.text_secondary);
    let icon_w = if icon.is_some() { 16.0 + 5.6 } else { 0.0 };
    vec2(
        text.size().x + icon_w + 13.6 * 2.0 + 2.0,
        text.size().y + 8.8 * 2.0 + 2.0,
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_styled_button_rect(
    painter: &Painter,
    rect: Rect,
    label: &str,
    icon: Option<(Icon, bool)>,
    kind: BtnKind,
    hover: bool,
    disabled: bool,
    p: &Palette,
) {
    let (mut bg, mut border, mut fg) = match kind {
        BtnKind::Primary => {
            let bg = if hover && !disabled {
                theme::mix(p.primary, p.bg_card, 0.1)
            } else {
                p.primary
            };
            (bg, Color32::TRANSPARENT, p.text_on_primary)
        }
        BtnKind::Default => {
            if hover && !disabled {
                (p.bg_section, p.border_secondary, p.text_primary)
            } else {
                (p.bg_card, p.btn_border, p.text_secondary)
            }
        }
    };
    if disabled {
        bg = with_opacity(bg, 0.4);
        border = with_opacity(border, 0.4);
        fg = with_opacity(fg, 0.4);
    }
    widgets::fill_stroke(painter, rect, 8.0, bg, Stroke::new(1.0, border));
    let galley = painter.layout_no_wrap(label.to_owned(), styled_button_font(), fg);
    let icon_w = if icon.is_some() { 16.0 + 5.6 } else { 0.0 };
    let content_w = icon_w + galley.size().x;
    let mut x = rect.center().x - content_w / 2.0;
    let cy = rect.center().y;
    if let Some((icon_id, true)) = icon {
        let ir = Rect::from_center_size(pos2(x + 8.0, cy), vec2(16.0, 16.0));
        icon::paint_icon(painter, icon_id, ir, fg);
        x += 16.0 + 5.6;
    }
    let text_rect = widgets::galley(painter, pos2(x, cy - galley.size().y / 2.0), galley, fg);
    if let Some((icon_id, false)) = icon {
        let ir = Rect::from_center_size(pos2(text_rect.right() + 5.6 + 8.0, cy), vec2(16.0, 16.0));
        icon::paint_icon(painter, icon_id, ir, fg);
    }
}

// -- explorer dialog helpers -------------------------------------------------

fn dialog_button_size(painter: &Painter, label: &str, p: &Palette) -> Vec2 {
    let text = painter.layout_no_wrap(
        label.to_owned(),
        theme::font(Weight::SemiBold, 12.8),
        p.primary,
    );
    vec2(
        text.size().x + 16.0 * 2.0 + 2.0,
        text.size().y + 7.2 * 2.0 + 2.0,
    )
}

fn dialog_block_height(
    painter: &Painter,
    message: &str,
    buttons: &[(&str, Action)],
    content_w: f32,
    p: &Palette,
) -> f32 {
    let msg_fmt = widgets::fmt_ls(theme::font(Weight::Medium, 14.4), p.text_muted, 0.0, None);
    let msg_h = widgets::layout_styled(painter, message, msg_fmt, content_w)
        .size()
        .y;
    let mut h = 48.0 * 2.0 + msg_h;
    for (label, _) in buttons {
        h += 12.0 + dialog_button_size(painter, label, p).y;
    }
    h
}

// -- FromTo pills ------------------------------------------------------------

fn fromto_placeholder_text(count: usize, kind: &str) -> String {
    format!("{count} {kind} format{}", if count == 1 { "" } else { "s" })
}

fn pill_width(
    painter: &Painter,
    option: Option<&CatalogFormat>,
    count: usize,
    kind: &str,
    p: &Palette,
) -> f32 {
    let content = match option {
        Some(format) => {
            let fmt = widgets::fmt_ls(
                theme::font(Weight::Bold, 16.8),
                p.text_primary,
                0.02 * 16.8,
                None,
            );
            let text_w = painter
                .layout_job(LayoutJob::single_section(
                    format!(".{}", format.ext_upper()),
                    fmt,
                ))
                .size()
                .x;
            22.0 + 8.8 + text_w
        }
        None => {
            let fmt = widgets::fmt_ls(
                theme::font(Weight::SemiBold, 15.2),
                p.text_muted,
                0.01 * 15.2,
                None,
            );
            painter
                .layout_job(LayoutJob::single_section(
                    fromto_placeholder_text(count, kind),
                    fmt,
                ))
                .size()
                .x
        }
    };
    (content + 15.2 * 2.0 + 2.0).max(160.0)
}

// -- Grid metrics ------------------------------------------------------------

struct GridMetrics {
    cols: usize,
    card_w: f32,
    grid_h: f32,
}

fn grid_metrics(n: usize, width: f32, card_h: f32) -> GridMetrics {
    let cols = (((width + 8.0) / 208.0).floor() as i32).max(1) as usize;
    let card_w = ((width - (cols as f32 - 1.0) * 8.0) / cols as f32).max(1.0);
    let row_count = if n == 0 { 0 } else { n.div_ceil(cols) };
    let grid_h = if row_count == 0 {
        0.0
    } else {
        row_count as f32 * card_h + (row_count as f32 - 1.0) * 8.0
    };
    GridMetrics {
        cols,
        card_w,
        grid_h,
    }
}

impl ConvertApp {
    fn paint_pick_page(
        &mut self,
        _ui: &mut Ui,
        ctx: &egui::Context,
        painter: &Painter,
        full: Rect,
        body: Rect,
        pointer: Option<Pos2>,
    ) {
        let p = self.palette;
        self.paint_header(painter, ctx, full, &p, pointer);
        if self.run.is_some() {
            self.paint_run_screen(painter, ctx, body, pointer);
            return;
        }
        let bar_rect = Rect::from_min_max(pos2(body.left(), body.bottom() - BAR_H), body.max);
        let main = Rect::from_min_max(
            pos2(body.left(), body.top() + HEADER_H),
            pos2(body.right(), bar_rect.top()),
        );
        let panel_w = if self.panel_open {
            PANEL_W.min(main.width() * 0.55)
        } else {
            0.0
        };
        let explorer_rect =
            Rect::from_min_max(main.min, pos2(main.right() - panel_w, main.bottom()));
        self.paint_explorer(painter, ctx, explorer_rect, pointer);
        if panel_w > 0.0 {
            let panel_rect = Rect::from_min_max(pos2(main.right() - panel_w, main.top()), main.max);
            self.paint_settings_panel(painter, ctx, panel_rect, pointer);
        }
        self.paint_action_bar(painter, ctx, bar_rect, pointer);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_fromto_pill(
        &mut self,
        painter: &Painter,
        rect: Rect,
        clip: Rect,
        pointer: Option<Pos2>,
        option: Option<&CatalogFormat>,
        count: usize,
        kind: &str,
        active: bool,
        action: Action,
        p: &Palette,
    ) {
        let hover = hovered(pointer, clip, rect);
        if let Some(format) = option {
            if active {
                painter.rect_filled(
                    rect.expand(2.0),
                    widgets::corner_radius(12.0),
                    theme::alpha(p.text_secondary, 0.15),
                );
            }
            let bg = if hover { p.bg_card } else { p.bg_section };
            let border = if active {
                p.text_secondary
            } else if hover {
                p.border_primary
            } else {
                Color32::TRANSPARENT
            };
            widgets::fill_stroke(painter, rect, 10.0, bg, Stroke::new(1.0, border));
            let fmt = widgets::fmt_ls(
                theme::font(Weight::Bold, 16.8),
                p.text_primary,
                0.02 * 16.8,
                None,
            );
            let galley = painter.layout_job(LayoutJob::single_section(
                format!(".{}", format.ext_upper()),
                fmt,
            ));
            let total = 22.0 + 8.8 + galley.size().x;
            let start_x = rect.center().x - total / 2.0;
            let icon_rect =
                Rect::from_center_size(pos2(start_x + 11.0, rect.center().y), vec2(22.0, 22.0));
            icon::paint_file_icon(
                painter,
                icon_rect,
                &format.format.extension,
                Some(&format.format.category),
                p.text_muted,
            );
            painter.galley(
                pos2(
                    start_x + 22.0 + 8.8,
                    rect.center().y - galley.size().y / 2.0,
                ),
                galley,
                p.text_primary,
            );
        } else {
            widgets::fill(painter, rect, 10.0, theme::alpha(p.bg_section, 0.60));
            widgets::dashed_rounded_rect(
                painter,
                rect,
                10.0,
                Stroke::new(1.0, theme::alpha(p.text_muted, 0.40)),
                4.0,
                3.0,
            );
            let fmt = widgets::fmt_ls(
                theme::font(Weight::SemiBold, 15.2),
                p.text_muted,
                0.01 * 15.2,
                None,
            );
            widgets::text_styled(
                painter,
                rect.center(),
                Align2::CENTER_CENTER,
                &fromto_placeholder_text(count, kind),
                fmt,
            );
        }
        self.push_hit(clip, rect, action, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_explorer_dialog(
        &mut self,
        painter: &Painter,
        block_top: f32,
        content_left: f32,
        content_w: f32,
        clip: Rect,
        scroll: f32,
        message: &str,
        buttons: &[(&str, Action)],
        pointer: Option<Pos2>,
        p: &Palette,
    ) -> f32 {
        let g = painter.with_clip_rect(clip);
        let pad_y = 48.0;
        let gap = 12.0;
        let msg_fmt = widgets::fmt_ls(theme::font(Weight::Medium, 14.4), p.text_muted, 0.0, None);
        let msg = widgets::layout_styled(painter, message, msg_fmt, content_w);
        let msg_w = msg.size().x;
        let msg_h = msg.size().y;
        let mut y = block_top + pad_y;
        g.galley(
            pos2(content_left + (content_w - msg_w) / 2.0, y - scroll),
            msg,
            p.text_muted,
        );
        y += msg_h;
        for (label, action) in buttons {
            y += gap;
            let size = dialog_button_size(painter, label, p);
            let rect = Rect::from_min_size(
                pos2(content_left + (content_w - size.x) / 2.0, y - scroll),
                size,
            );
            let hover = hovered(pointer, clip, rect);
            let (bg, border, fg) = if hover {
                (p.primary, p.primary, p.text_on_primary)
            } else {
                (p.bg_card, p.border_primary, p.primary)
            };
            g.rect(
                rect,
                widgets::corner_radius(8.0),
                bg,
                Stroke::new(1.0, border),
                StrokeKind::Inside,
            );
            widgets::text(
                &g,
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                theme::font(Weight::SemiBold, 12.8),
                fg,
            );
            self.push_hit(clip, rect, action.clone(), None);
            y += size.y;
        }
        y - block_top + pad_y
    }

    fn paint_explorer(
        &mut self,
        painter: &Painter,
        ctx: &egui::Context,
        rect: Rect,
        pointer: Option<Pos2>,
    ) {
        let p = self.palette;
        let clip = rect;
        painter.rect_filled(rect, 0.0, p.bg_page);
        let pad = 20.0;
        let left = rect.left() + pad;
        let right = rect.right() - pad;
        let width = (right - left).max(1.0);

        // -- FromTo row -----------------------------------------------------
        let from_opt = self.from_format().cloned();
        let to_opt = self.to_format().cloned();
        let from_count = self.from_count();
        let to_count = self.to_count();
        let row_top = rect.top() + pad;
        let pills_y = row_top + 2.4;
        let pill_h = 46.0;
        let from_w = pill_width(painter, from_opt.as_ref(), from_count, "input", &p);
        let to_w = pill_width(painter, to_opt.as_ref(), to_count, "output", &p);
        let gap = 13.6;
        let arrow_w = 30.0;
        let total = from_w + gap + arrow_w + gap + to_w;
        let start_x = rect.center().x - total / 2.0;
        let from_rect = Rect::from_min_size(pos2(start_x, pills_y), vec2(from_w, pill_h));
        let arrow_rect = Rect::from_min_size(
            pos2(from_rect.right() + gap, pills_y),
            vec2(arrow_w, pill_h),
        );
        let to_rect =
            Rect::from_min_size(pos2(arrow_rect.right() + gap, pills_y), vec2(to_w, pill_h));
        self.paint_fromto_pill(
            painter,
            from_rect,
            clip,
            pointer,
            from_opt.as_ref(),
            from_count,
            "input",
            self.direction == Direction::From,
            Action::SetDirection(Direction::From),
            &p,
        );
        let arrow_ir = Rect::from_center_size(arrow_rect.center(), vec2(30.0, 30.0));
        icon::paint_icon(painter, Icon::ArrowRight, arrow_ir, p.text_muted);
        self.paint_fromto_pill(
            painter,
            to_rect,
            clip,
            pointer,
            to_opt.as_ref(),
            to_count,
            "output",
            self.direction == Direction::To,
            Action::SetDirection(Direction::To),
            &p,
        );

        // -- Search row -----------------------------------------------------
        let search_top = row_top + 2.4 + pill_h + 2.4 + 8.0 + 12.0;
        let search_h = 38.2;
        let search_rect = Rect::from_min_size(pos2(left, search_top), vec2(width, search_h));
        self.search_edit_rect = search_rect;
        let focused = ctx.memory(|memory| memory.has_focus(Id::new(SEARCH_EDIT_ID)));
        if focused {
            painter.rect_filled(
                search_rect.expand(2.0),
                widgets::corner_radius(8.0),
                theme::alpha(p.primary, 0.15),
            );
        }
        let (s_bg, s_border) = if focused {
            (p.bg_card, p.primary)
        } else {
            (p.bg_section, Color32::TRANSPARENT)
        };
        widgets::fill_stroke(painter, search_rect, 6.0, s_bg, Stroke::new(1.0, s_border));
        let search_icon_rect = Rect::from_center_size(
            pos2(search_rect.left() + 13.6 + 8.0, search_rect.center().y),
            vec2(16.0, 16.0),
        );
        icon::paint_icon(painter, Icon::Search, search_icon_rect, p.text_muted);
        if self.search_input.is_empty() {
            widgets::text(
                painter,
                pos2(search_rect.left() + 38.4, search_rect.center().y),
                Align2::LEFT_CENTER,
                "Search formats...",
                theme::font(Weight::Regular, 14.0),
                p.text_muted,
            );
        }
        // Clicking the padding strips focuses the real TextEdit placed on top.
        self.push_hit(
            clip,
            Rect::from_min_max(
                search_rect.min,
                pos2(search_rect.left() + 38.4, search_rect.bottom()),
            ),
            Action::FocusSearch,
            None,
        );
        self.push_hit(
            clip,
            Rect::from_min_max(
                pos2(search_rect.right() - 35.2, search_rect.top()),
                search_rect.max,
            ),
            Action::FocusSearch,
            None,
        );
        if !self.search_input.is_empty() {
            let clear_rect = Rect::from_center_size(
                pos2(search_rect.right() - 9.6 - 11.0, search_rect.center().y),
                vec2(22.0, 22.0),
            );
            let clear_hover = hovered(pointer, clip, clear_rect);
            if clear_hover {
                widgets::fill(painter, clear_rect, 4.0, p.bg_section);
            }
            let clear_icon = Rect::from_center_size(clear_rect.center(), vec2(14.0, 14.0));
            icon::paint_icon(
                painter,
                Icon::X,
                clear_icon,
                if clear_hover {
                    p.text_primary
                } else {
                    p.text_muted
                },
            );
            self.push_hit(clip, clear_rect, Action::SearchClear, None);
        }

        // -- Category chips -------------------------------------------------
        let mut chip_row_y = search_top + search_h + 12.0;
        let mut chip_x = left;
        for category in Category::ALL {
            let (label, icon_id) = category_chip(category);
            let label_font = theme::font(Weight::Medium, 12.0);
            let label_w = painter
                .layout_no_wrap(label.to_owned(), label_font.clone(), p.text_secondary)
                .size()
                .x;
            let chip_w = 40.8 + label_w;
            if chip_x > left + 0.01 && chip_x + chip_w > right + 0.01 {
                chip_row_y += 24.0 + 6.4;
                chip_x = left;
            }
            let chip_rect = Rect::from_min_size(pos2(chip_x, chip_row_y), vec2(chip_w, 24.0));
            let selected = self.categories.contains(&category);
            let chip_hover = hovered(pointer, clip, chip_rect);
            let (bg, border, fg, icon_color) = if selected {
                (p.primary, p.primary, p.text_on_primary, p.text_on_primary)
            } else if chip_hover {
                (
                    p.bg_light,
                    Color32::TRANSPARENT,
                    p.text_primary,
                    p.text_secondary,
                )
            } else {
                (
                    p.bg_section,
                    Color32::TRANSPARENT,
                    p.text_secondary,
                    p.text_muted,
                )
            };
            widgets::fill_stroke(painter, chip_rect, 6.0, bg, Stroke::new(1.0, border));
            let ic_rect = Rect::from_center_size(
                pos2(chip_rect.left() + 1.0 + 9.6 + 7.0, chip_rect.center().y),
                vec2(14.0, 14.0),
            );
            icon::paint_icon(painter, icon_id, ic_rect, icon_color);
            widgets::text(
                painter,
                pos2(
                    chip_rect.left() + 1.0 + 9.6 + 14.0 + 5.6,
                    chip_rect.center().y,
                ),
                Align2::LEFT_CENTER,
                label,
                label_font,
                fg,
            );
            self.push_hit(clip, chip_rect, Action::ToggleCategory(category), None);
            chip_x += chip_w + 6.4;
        }
        let chips_bottom = chip_row_y + 24.0;
        let list_top = chips_bottom + pad;
        let list_rect = Rect::from_min_max(pos2(rect.left(), list_top), rect.max);
        let list_h = list_rect.height();

        // -- List metrics ---------------------------------------------------
        let rows: Vec<RowInfo> = self
            .current_rows()
            .into_iter()
            .map(|row| RowInfo {
                id: row.identifier.clone(),
                ext: row.ext_upper(),
                name: row.format.name.clone(),
                category: row.format.category.clone(),
            })
            .collect();
        let n = rows.len();
        let card_h = 54.68;
        let empty = n == 0;
        let show_clear = !self.categories.is_empty() || !self.search_term.is_empty();
        let show_all_btn = self.direction == Direction::From && !self.show_all;
        let mut empty_btns: Vec<(&str, Action)> = Vec::new();
        if empty {
            if show_clear {
                empty_btns.push(("Clear filters", Action::ClearFilters));
            }
            if show_all_btn {
                empty_btns.push(("Show all", Action::ShowAll));
            }
        }
        let trailer = !empty && self.direction == Direction::From && !self.show_all;
        let empty_h = if empty {
            dialog_block_height(painter, "No matching formats found", &empty_btns, width, &p)
        } else {
            0.0
        };
        let trailer_h = if trailer {
            dialog_block_height(
                painter,
                "Didn't find what you were looking for?",
                &[("Show all", Action::ShowAll)],
                width,
                &p,
            )
        } else {
            0.0
        };
        let header_fmt = widgets::fmt_ls(
            theme::font(Weight::SemiBold, 11.2),
            p.text_muted,
            0.04 * 11.2,
            None,
        );
        let header_text = format!("{n} FORMAT{}", if n == 1 { "" } else { "S" });
        let header_galley = painter.layout_job(LayoutJob::single_section(header_text, header_fmt));
        let header_h = header_galley.size().y + 10.4;

        let mut metrics = grid_metrics(n, width, card_h);
        let mut content_h = header_h
            + if empty {
                empty_h
            } else {
                metrics.grid_h + trailer_h
            }
            + pad;
        let mut overflow = false;
        if content_h > list_h + 0.01 {
            overflow = true;
            metrics = grid_metrics(n, (width - 15.0).max(1.0), card_h);
            content_h = header_h
                + if empty {
                    empty_h
                } else {
                    metrics.grid_h + trailer_h
                }
                + pad;
        }
        let _ = overflow;
        let max_scroll = (content_h - list_h).max(0.0);
        self.format_scroll = self.format_scroll.clamp(0.0, max_scroll);
        self.grid_cols = metrics.cols;
        self.grid_rows = if empty { 0 } else { n.div_ceil(metrics.cols) };

        let grid_top = list_top + header_h;
        if !empty && self.reveal_card {
            if let Some(focus) = self.card_focus {
                if focus < n {
                    let row = focus / metrics.cols;
                    let top_rel = (grid_top + row as f32 * (card_h + 8.0)) - list_top;
                    let bottom_rel = top_rel + card_h;
                    let mut s = self.format_scroll;
                    if top_rel < s {
                        s = top_rel;
                    } else if bottom_rel > s + list_h {
                        s = bottom_rel - list_h;
                    }
                    self.format_scroll = s.clamp(0.0, max_scroll);
                }
            }
        }
        self.reveal_card = false;
        let scroll = self.format_scroll;

        // -- Paint list -----------------------------------------------------
        let g = painter.with_clip_rect(list_rect);
        g.galley(pos2(left, list_top - scroll), header_galley, p.text_muted);
        let content_w = metrics.card_w * metrics.cols as f32 + (metrics.cols as f32 - 1.0) * 8.0;
        if empty {
            self.paint_explorer_dialog(
                painter,
                grid_top,
                left,
                content_w,
                list_rect,
                scroll,
                "No matching formats found",
                &empty_btns,
                pointer,
                &p,
            );
        } else {
            let selected_id: Option<String> = match self.direction {
                Direction::From => self.from_id.clone(),
                Direction::To => self.to_id.clone(),
            };
            let card_w = metrics.card_w;
            let text_w = (card_w - 87.0).max(1.0);
            let ext_fmt = widgets::fmt_ls(
                theme::font(Weight::ExtraBold, 13.6),
                p.text_primary,
                0.02 * 13.6,
                Some(16.32),
            );
            let name_fmt = widgets::fmt_ls(
                theme::font(Weight::Regular, 11.2),
                p.text_muted,
                0.0,
                Some(14.56),
            );
            for (index, row) in rows.iter().enumerate() {
                let col = index % metrics.cols;
                let grid_row = index / metrics.cols;
                let card_rect = Rect::from_min_size(
                    pos2(
                        left + col as f32 * (card_w + 8.0),
                        grid_top + grid_row as f32 * (card_h + 8.0) - scroll,
                    ),
                    vec2(card_w, card_h),
                );
                if card_rect.bottom() < list_rect.top() - 4.0
                    || card_rect.top() > list_rect.bottom() + 4.0
                {
                    continue;
                }
                let selected = selected_id.as_deref() == Some(row.id.as_str());
                let card_hover = hovered(pointer, list_rect, card_rect);
                if selected {
                    g.rect_filled(
                        card_rect.expand(3.0),
                        widgets::corner_radius(13.0),
                        theme::alpha(p.primary, 0.20),
                    );
                }
                let border = if selected || card_hover {
                    p.primary
                } else {
                    p.border_primary
                };
                widgets::fill_stroke(&g, card_rect, 10.0, p.bg_card, Stroke::new(1.5, border));
                let content_x = card_rect.left() + 13.5;
                let content_top = card_rect.top() + 11.9;
                let icon_rect = Rect::from_min_size(
                    pos2(content_x, content_top + (30.88 - 22.0) / 2.0),
                    vec2(22.0, 22.0),
                );
                icon::paint_file_icon(&g, icon_rect, &row.ext, Some(&row.category), p.text_muted);
                let text_x = content_x + 22.0 + 8.0;
                let ext_galley = painter.layout_job(LayoutJob::single_section(
                    format!(".{}", row.ext),
                    ext_fmt.clone(),
                ));
                g.galley(pos2(text_x, content_top), ext_galley, p.text_primary);
                let name_galley =
                    widgets::truncate_styled(painter, &row.name, name_fmt.clone(), text_w);
                g.galley(pos2(text_x, content_top + 16.32), name_galley, p.text_muted);
                if selected {
                    let check_box = Rect::from_center_size(
                        pos2(card_rect.right() - 13.5 - 11.0, card_rect.center().y),
                        vec2(22.0, 22.0),
                    );
                    let check_icon = Rect::from_center_size(check_box.center(), vec2(14.0, 14.0));
                    icon::paint_icon(&g, Icon::Check, check_icon, p.primary);
                }
                self.push_hit(
                    list_rect,
                    card_rect,
                    Action::SelectFormat(row.id.clone()),
                    None,
                );
            }
            let grid_bottom = grid_top + metrics.grid_h;
            if trailer {
                self.paint_explorer_dialog(
                    painter,
                    grid_bottom,
                    left,
                    content_w,
                    list_rect,
                    scroll,
                    "Didn't find what you were looking for?",
                    &[("Show all", Action::ShowAll)],
                    pointer,
                    &p,
                );
            }
        }

        if max_scroll > 0.0 {
            let thumb_h = (list_h * (list_h / content_h)).clamp(24.0, list_h);
            let travel = (list_h - thumb_h).max(0.0);
            let thumb_y = list_rect.top() + (scroll / max_scroll) * travel;
            let thumb =
                Rect::from_min_size(pos2(rect.right() - 15.0 + 3.5, thumb_y), vec2(8.0, thumb_h));
            g.rect_filled(
                thumb,
                widgets::corner_radius(4.0),
                theme::alpha(p.text_muted, 0.40),
            );
        }
        self.scroll_regions.push(ScrollRegion {
            rect: list_rect,
            kind: ScrollKind::Format,
            max: max_scroll,
        });
    }

    // -- action bar ----------------------------------------------------------

    fn paint_action_bar(
        &mut self,
        painter: &Painter,
        _ctx: &egui::Context,
        rect: Rect,
        pointer: Option<Pos2>,
    ) {
        let p = self.palette;
        let clip = rect;
        painter.rect_filled(rect, 0.0, p.bg_card);
        painter.rect_filled(
            Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 1.0)),
            0.0,
            p.border_primary,
        );
        let inner_left = rect.left() + 20.0;
        let inner_right = rect.right() - 20.0;
        let cy = rect.center().y;

        // Right-aligned buttons (primary action + optional Back).
        let primary_label = if self.direction == Direction::From {
            "Next"
        } else {
            "Convert"
        };
        let primary_icon = if self.direction == Direction::From {
            Some(Icon::ArrowRight)
        } else {
            None
        };
        let primary_enabled = if self.direction == Direction::From {
            self.can_next()
        } else {
            self.can_convert()
        };
        let primary_size = styled_button_size(painter, primary_label, primary_icon, &p);
        let primary_rect = Rect::from_min_size(
            pos2(inner_right - primary_size.x, cy - primary_size.y / 2.0),
            primary_size,
        );
        let primary_hover = primary_enabled && hovered(pointer, clip, primary_rect);
        paint_styled_button_rect(
            painter,
            primary_rect,
            primary_label,
            primary_icon.map(|icon_id| (icon_id, false)),
            BtnKind::Primary,
            primary_hover,
            !primary_enabled,
            &p,
        );
        if primary_enabled {
            let action = if self.direction == Direction::From {
                Action::Next
            } else {
                Action::Convert
            };
            self.push_hit(clip, primary_rect, action, None);
        }

        let mut buttons_left = primary_rect.left();
        if self.direction == Direction::To {
            let back_size = styled_button_size(painter, "Back", Some(Icon::ArrowLeft), &p);
            let back_rect = Rect::from_min_size(
                pos2(buttons_left - 12.0 - back_size.x, cy - back_size.y / 2.0),
                back_size,
            );
            let back_hover = hovered(pointer, clip, back_rect);
            paint_styled_button_rect(
                painter,
                back_rect,
                "Back",
                Some((Icon::ArrowLeft, true)),
                BtnKind::Default,
                back_hover,
                false,
                &p,
            );
            self.push_hit(clip, back_rect, Action::Back, None);
            buttons_left = back_rect.left();
        }

        // File badges (clipped to the space before the buttons).
        let badges_right = buttons_left - 12.0;
        if badges_right > inner_left {
            let badges_clip = Rect::from_min_max(
                pos2(inner_left, rect.top() + 1.0),
                pos2(badges_right, rect.bottom()),
            );
            let g = painter.with_clip_rect(badges_clip);
            let badge_h = 44.9;
            let badge_y = cy - badge_h / 2.0;
            let name_font = theme::font(Weight::SemiBold, 13.0);
            let size_font = theme::font(Weight::Regular, 11.0);
            let name_tfmt = widgets::fmt_ls(name_font.clone(), p.text_primary, 0.0, Some(16.9));
            let size_tfmt = widgets::fmt_ls(size_font.clone(), p.text_muted, 0.0, Some(13.2));
            let mut x = inner_left;
            let badge_files: Vec<(u64, String, u64, String)> = self
                .files
                .iter()
                .map(|file| {
                    (
                        file.id,
                        file.name.clone(),
                        file.size,
                        file.ext_lower.clone(),
                    )
                })
                .collect();
            for (file_id, file_name, file_size, file_ext) in &badge_files {
                let size_text = badge_size(*file_size);
                let name_w = painter
                    .layout_no_wrap(file_name.clone(), name_font.clone(), p.text_primary)
                    .size()
                    .x;
                let size_w = painter
                    .layout_no_wrap(size_text.clone(), size_font.clone(), p.text_muted)
                    .size()
                    .x;
                let text_w = name_w.max(size_w).min(207.2).max(1.0);
                let badge_w = 72.8 + text_w;
                let badge_rect = Rect::from_min_size(pos2(x, badge_y), vec2(badge_w, badge_h));
                let badge_hover = hovered(pointer, badges_clip, badge_rect);
                let border = if badge_hover {
                    p.border_secondary
                } else {
                    p.border_primary
                };
                widgets::fill_stroke(&g, badge_rect, 8.0, p.bg_section, Stroke::new(1.0, border));
                let icon_rect = Rect::from_center_size(
                    pos2(badge_rect.left() + 1.0 + 10.4 + 8.0, badge_rect.center().y),
                    vec2(16.0, 16.0),
                );
                icon::paint_file_icon(&g, icon_rect, file_ext, None, p.text_muted);
                let text_x = badge_rect.left() + 35.4;
                let name_galley =
                    widgets::truncate_styled(painter, file_name, name_tfmt.clone(), text_w);
                g.galley(
                    pos2(text_x, badge_rect.top() + 7.4),
                    name_galley,
                    p.text_primary,
                );
                let size_galley =
                    widgets::truncate_styled(painter, &size_text, size_tfmt.clone(), text_w);
                g.galley(
                    pos2(text_x, badge_rect.top() + 7.4 + 16.9),
                    size_galley,
                    p.text_muted,
                );
                let remove_rect = Rect::from_min_size(
                    pos2(
                        badge_rect.right() - 1.0 - 10.4 - 18.0,
                        badge_rect.center().y - 9.0,
                    ),
                    vec2(18.0, 18.0),
                );
                let remove_hover = hovered(pointer, badges_clip, remove_rect);
                if remove_hover {
                    widgets::fill(&g, remove_rect, 4.0, theme::alpha(p.danger, 0.10));
                }
                let remove_icon = Rect::from_center_size(remove_rect.center(), vec2(14.0, 14.0));
                icon::paint_icon(
                    &g,
                    Icon::X,
                    remove_icon,
                    if remove_hover { p.danger } else { p.text_muted },
                );
                self.push_hit(badges_clip, remove_rect, Action::RemoveFile(*file_id), None);
                x += badge_w + 8.0;
            }
            let add_rect = Rect::from_min_size(pos2(x, badge_y), vec2(badge_h, badge_h));
            widgets::dashed_rounded_rect(
                &g,
                add_rect,
                8.0,
                Stroke::new(1.0, p.border_secondary),
                4.0,
                3.0,
            );
            let plus_rect = Rect::from_center_size(add_rect.center(), vec2(16.0, 16.0));
            icon::paint_icon(&g, Icon::Plus, plus_rect, p.text_primary);
            self.push_hit(badges_clip, add_rect, Action::AddFiles, None);
        }
    }

    // -- settings panel ------------------------------------------------------

    fn paint_settings_panel(
        &mut self,
        painter: &Painter,
        ctx: &egui::Context,
        rect: Rect,
        pointer: Option<Pos2>,
    ) {
        let p = self.palette;
        let clip = rect;
        painter.rect_filled(rect, 0.0, p.bg_card);
        painter.rect_filled(
            Rect::from_min_max(rect.min, pos2(rect.left() + 1.0, rect.bottom())),
            0.0,
            p.border_primary,
        );
        let inner_left = rect.left() + 1.0;
        let inner_right = rect.right();

        // Header.
        let header_top = rect.top() + 16.0;
        let row_center_y = header_top + 18.0;
        widgets::text(
            painter,
            pos2(inner_left + 20.0, row_center_y),
            Align2::LEFT_CENTER,
            "Conversion settings",
            theme::font(Weight::Bold, 15.2),
            p.text_primary,
        );
        let close_rect = Rect::from_min_size(
            pos2(inner_right - 16.0 - 36.0, header_top),
            vec2(36.0, 36.0),
        );
        self.paint_icon_button(
            painter,
            close_rect,
            Icon::X,
            Action::PanelClose,
            None,
            false,
            false,
            pointer,
            clip,
            &p,
        );
        if self.active_settings_count() > 0 {
            let reset_galley = painter.layout_no_wrap(
                "Reset".to_owned(),
                theme::font(Weight::SemiBold, 12.8),
                p.primary,
            );
            let rw = reset_galley.size().x + 16.0;
            let rh = reset_galley.size().y + 11.2;
            let reset_rect = Rect::from_min_size(
                pos2(close_rect.left() - 8.0 - rw, row_center_y - rh / 2.0),
                vec2(rw, rh),
            );
            let reset_hover = hovered(pointer, clip, reset_rect);
            if reset_hover {
                widgets::fill(painter, reset_rect, 6.0, theme::alpha(p.primary, 0.10));
            }
            widgets::galley(
                painter,
                pos2(
                    reset_rect.center().x - reset_galley.size().x / 2.0,
                    reset_rect.center().y - reset_galley.size().y / 2.0,
                ),
                reset_galley,
                p.primary,
            );
            self.push_hit(clip, reset_rect, Action::PanelReset, None);
        }

        let body_top = header_top + 36.0 + 12.0;
        let body_rect =
            Rect::from_min_max(pos2(inner_left, body_top), pos2(inner_right, rect.bottom()));
        let content_left = inner_left + 20.0;
        let content_w = (inner_right - 20.0 - content_left).max(1.0);

        // -- Layout (content coordinates) -----------------------------------
        let h3_fmt = widgets::fmt_ls(
            theme::font(Weight::Bold, 11.2),
            p.text_secondary,
            0.06 * 11.2,
            None,
        );
        let label_fmt = widgets::fmt_ls(
            theme::font(Weight::SemiBold, 12.8),
            p.text_primary,
            0.0,
            None,
        );
        let note_fmt = widgets::fmt_ls(theme::font(Weight::Regular, 12.0), p.text_muted, 0.0, None);

        let mut cy = body_top + 4.0;
        let out_h3 = painter.layout_job(LayoutJob::single_section(
            "OUTPUT".to_owned(),
            h3_fmt.clone(),
        ));
        let out_h3_y = cy;
        cy += out_h3.size().y + 8.0;
        let out_label = painter.layout_job(LayoutJob::single_section(
            "Output folder".to_owned(),
            label_fmt.clone(),
        ));
        let out_label_y = cy;
        cy += out_label.size().y + 8.0;

        let input_row_y = cy;
        let row_h = 35.0;
        let browse_size = styled_button_size(painter, "Browse", None, &p);
        let input_w = (content_w - browse_size.x - 8.0).max(1.0);
        let input_rect = Rect::from_min_size(pos2(content_left, input_row_y), vec2(input_w, row_h));
        let browse_rect = Rect::from_min_size(
            pos2(
                content_left + content_w - browse_size.x,
                input_row_y + (row_h - browse_size.y) / 2.0,
            ),
            browse_size,
        );
        cy += row_h + 8.0;

        let note1 = widgets::layout_styled(
            painter,
            "If left empty, files are saved next to the input.",
            note_fmt.clone(),
            content_w,
        );
        let note1_y = cy;
        cy += note1.size().y + 8.0;

        let exists_label = painter.layout_job(LayoutJob::single_section(
            "If a file already exists".to_owned(),
            label_fmt.clone(),
        ));
        let exists_label_y = cy;
        cy += exists_label.size().y + 8.0;

        let choice_font = theme::font(Weight::SemiBold, 12.8);
        let choice_probe = painter.layout_no_wrap(
            "Overwrite".to_owned(),
            choice_font.clone(),
            p.text_secondary,
        );
        let choice_h = choice_probe.size().y + 5.6 * 2.0;
        let seg_rect = Rect::from_min_size(pos2(content_left, cy), vec2(content_w, choice_h + 6.0));
        cy += seg_rect.height() + 20.0;

        let fmt_h3 = painter.layout_job(LayoutJob::single_section("FORMAT".to_owned(), h3_fmt));
        let fmt_h3_y = cy;
        cy += fmt_h3.size().y + 8.0;

        let to_format = self.to_format().cloned();
        let format_text = to_format.as_ref().map(|to| {
            let text = format!("Converting to {} ({}).", to.format.name, to.ext_upper());
            widgets::layout_styled(
                painter,
                &text,
                widgets::fmt_ls(
                    theme::font(Weight::Regular, 12.8),
                    p.text_secondary,
                    0.0,
                    None,
                ),
                content_w,
            )
        });
        let format_note = to_format.as_ref().map(|_| {
            widgets::layout_styled(
                painter,
                "This format doesn't expose any extra settings.",
                note_fmt.clone(),
                content_w,
            )
        });
        let format_text_y = cy;
        if let Some(galley) = &format_text {
            cy += galley.size().y + 8.0;
            if let Some(note) = &format_note {
                cy += note.size().y;
            }
        } else {
            let empty = widgets::layout_styled(
                painter,
                "Pick an output format to see its settings.",
                widgets::fmt_ls(theme::font(Weight::Regular, 13.6), p.text_muted, 0.0, None),
                content_w,
            );
            cy += 32.0 + empty.size().y + 32.0;
        }
        let content_total = (cy - body_top) + 20.0;
        let req = (cy - body_top) + 20.0;
        let _ = content_total;
        let max_scroll = (req - body_rect.height()).max(0.0);
        self.panel_scroll = self.panel_scroll.clamp(0.0, max_scroll);
        let scroll = self.panel_scroll;
        self.output_edit_rect = Rect::from_min_size(
            pos2(input_rect.left(), input_rect.top() - scroll),
            input_rect.size(),
        );

        // -- Paint -----------------------------------------------------------
        let g = painter.with_clip_rect(body_rect);
        g.galley(
            pos2(content_left, out_h3_y - scroll),
            out_h3,
            p.text_secondary,
        );
        g.galley(
            pos2(content_left, out_label_y - scroll),
            out_label,
            p.text_primary,
        );

        let input_focused = ctx.memory(|memory| memory.has_focus(Id::new(OUTPUT_EDIT_ID)));
        let input_paint = Rect::from_min_size(
            pos2(input_rect.left(), input_rect.top() - scroll),
            input_rect.size(),
        );
        if input_focused {
            g.rect_filled(
                input_paint.expand(2.0),
                widgets::corner_radius(8.0),
                theme::alpha(p.primary, 0.15),
            );
        }
        let (ibg, iborder) = if input_focused {
            (p.bg_card, p.primary)
        } else {
            (p.bg_section, Color32::TRANSPARENT)
        };
        widgets::fill_stroke(&g, input_paint, 6.0, ibg, Stroke::new(1.0, iborder));
        if self.output_dir.is_empty() {
            widgets::text(
                &g,
                pos2(input_paint.left() + 10.4, input_paint.center().y),
                Align2::LEFT_CENTER,
                "Same folder as input file",
                theme::font(Weight::Regular, 13.6),
                p.text_muted,
            );
        }
        self.push_hit(
            body_rect,
            Rect::from_min_max(
                input_paint.min,
                pos2(input_paint.left() + 10.4, input_paint.bottom()),
            ),
            Action::FocusOutputDir,
            None,
        );
        self.push_hit(
            body_rect,
            Rect::from_min_max(
                pos2(input_paint.right() - 10.4, input_paint.top()),
                input_paint.max,
            ),
            Action::FocusOutputDir,
            None,
        );

        let browse_paint = Rect::from_min_size(
            pos2(browse_rect.left(), browse_rect.top() - scroll),
            browse_rect.size(),
        );
        let browse_hover = hovered(pointer, body_rect, browse_paint);
        paint_styled_button_rect(
            &g,
            browse_paint,
            "Browse",
            None,
            BtnKind::Default,
            browse_hover,
            false,
            &p,
        );
        self.push_hit(body_rect, browse_paint, Action::BrowseOutputDir, None);

        g.galley(pos2(content_left, note1_y - scroll), note1, p.text_muted);
        g.galley(
            pos2(content_left, exists_label_y - scroll),
            exists_label,
            p.text_primary,
        );

        let seg_paint = Rect::from_min_size(
            pos2(seg_rect.left(), seg_rect.top() - scroll),
            seg_rect.size(),
        );
        widgets::fill(&g, seg_paint, 8.0, p.bg_section);
        let seg_w = (seg_paint.width() - 6.0 - 3.0) / 2.0;
        for (index, (label, value)) in [("Rename", false), ("Overwrite", true)]
            .into_iter()
            .enumerate()
        {
            let seg_choice = Rect::from_min_size(
                pos2(
                    seg_paint.left() + 3.0 + index as f32 * (seg_w + 3.0),
                    seg_paint.top() + 3.0,
                ),
                vec2(seg_w, choice_h),
            );
            let selected = self.overwrite == value;
            let seg_hover = hovered(pointer, body_rect, seg_choice);
            let (bg, fg) = if selected {
                let bg = if self.palette.dark {
                    p.bg_light
                } else {
                    p.bg_card
                };
                (bg, p.text_primary)
            } else if seg_hover {
                (Color32::TRANSPARENT, p.text_primary)
            } else {
                (Color32::TRANSPARENT, p.text_secondary)
            };
            if selected && !self.palette.dark {
                widgets::soft_shadow(&g, seg_choice, 5.0, 1.0, 3.0, 0.0, black(0.12));
            }
            if bg.a() > 0 {
                widgets::fill(&g, seg_choice, 5.0, bg);
            }
            widgets::text(
                &g,
                seg_choice.center(),
                Align2::CENTER_CENTER,
                label,
                choice_font.clone(),
                fg,
            );
            self.push_hit(body_rect, seg_choice, Action::SetOverwrite(value), None);
        }

        g.galley(
            pos2(content_left, fmt_h3_y - scroll),
            fmt_h3,
            p.text_secondary,
        );
        if let (Some(text), Some(note)) = (&format_text, &format_note) {
            let ty = format_text_y - scroll;
            g.galley(pos2(content_left, ty), text.clone(), p.text_secondary);
            g.galley(
                pos2(content_left, ty + text.size().y + 8.0),
                note.clone(),
                p.text_muted,
            );
        } else {
            let empty = widgets::layout_styled(
                painter,
                "Pick an output format to see its settings.",
                widgets::fmt_ls(theme::font(Weight::Regular, 13.6), p.text_muted, 0.0, None),
                content_w,
            );
            let ey = format_text_y - scroll + 32.0;
            g.galley(
                pos2(content_left + (content_w - empty.size().x) / 2.0, ey),
                empty,
                p.text_muted,
            );
        }

        if max_scroll > 0.0 {
            let list_h = body_rect.height();
            let thumb_h = (list_h * (list_h / req)).clamp(24.0, list_h);
            let travel = (list_h - thumb_h).max(0.0);
            let thumb_y = body_rect.top() + (scroll / max_scroll) * travel;
            let thumb = Rect::from_min_size(pos2(rect.right() - 9.0, thumb_y), vec2(6.0, thumb_h));
            g.rect_filled(
                thumb,
                widgets::corner_radius(3.0),
                theme::alpha(p.text_muted, 0.40),
            );
        }
        self.scroll_regions.push(ScrollRegion {
            rect: body_rect,
            kind: ScrollKind::Panel,
            max: max_scroll,
        });
    }
    // -- run screen -----------------------------------------------------------

    fn paint_run_screen(
        &mut self,
        painter: &Painter,
        ctx: &egui::Context,
        body: Rect,
        pointer: Option<Pos2>,
    ) {
        let p = self.palette;
        let area = Rect::from_min_max(pos2(body.left(), body.top() + HEADER_H), body.max);
        let clip = area;
        painter.rect_filled(area, 0.0, p.bg_page);
        let Some(run) = self.run.as_ref() else {
            return;
        };
        let state = run.state;
        let pct = run.pct.clamp(0.0, 1.0);
        let count = run.output_count();
        let current = run.current.clone();
        let detail_text = if state == RunState::Running {
            None
        } else {
            run.detail.clone()
        };
        let logs = run.logs.clone();
        let bar_color = match state {
            RunState::Running | RunState::Paused => p.primary,
            RunState::Done => p.success,
            RunState::Error => p.danger,
        };
        let title = match state {
            RunState::Running => {
                if current.is_empty() {
                    "Converting...".to_owned()
                } else {
                    format!("Converting {current}...")
                }
            }
            RunState::Paused => "Conversion paused".to_owned(),
            RunState::Done => format!("Converted {}!", plural(count)),
            RunState::Error => "Conversion failed".to_owned(),
        };
        let first = self
            .files
            .first()
            .map(|file| (file.name.clone(), file.size, file.ext_lower.clone()));
        let from_format = self.from_format().cloned();
        let to_format = self.to_format().cloned();

        let card_w = ((area.width() - 64.0).max(1.0)).min(500.0);
        let title_fmt = widgets::fmt_ls(theme::font(Weight::Thin, 24.0), p.text_primary, 0.0, None);
        let title_galley = wrap_centered(painter, &title, title_fmt, card_w, usize::MAX);
        let detail_fmt = widgets::fmt_ls(
            theme::font(Weight::Regular, 13.6),
            p.text_muted,
            0.0,
            Some(19.04),
        );
        let detail_galley = detail_text
            .as_ref()
            .map(|text| wrap_centered(painter, text, detail_fmt, card_w, 2));

        // Badge metrics.
        let name_font = theme::font(Weight::SemiBold, 13.0);
        let size_font = theme::font(Weight::Regular, 11.0);
        let name_tfmt = widgets::fmt_ls(name_font.clone(), p.text_primary, 0.0, Some(16.9));
        let size_tfmt = widgets::fmt_ls(size_font.clone(), p.text_muted, 0.0, Some(13.2));
        let badge = first.as_ref().map(|(name, size, _)| {
            let size_text = badge_size(*size);
            let name_w = painter
                .layout_no_wrap(name.clone(), name_font.clone(), p.text_primary)
                .size()
                .x;
            let size_w = painter
                .layout_no_wrap(size_text.clone(), size_font.clone(), p.text_muted)
                .size()
                .x;
            let text_w = name_w.max(size_w).min(233.2).max(1.0);
            (name.clone(), size_text, text_w, 46.8 + text_w)
        });
        let badge_h = 44.9;
        let status_h = badge_h + 16.0 + 8.0 + title_galley.size().y + 16.0 - 8.0 + 38.08;
        let action_h = 44.0;
        let card_h = 16.0 + 56.0 + 28.0 + 120.0 + 12.0 + action_h + 16.0;
        let block_h = status_h + 20.0 + card_h;
        let content_top = area.top() + 32.0;
        let avail_h = (area.height() - 64.0).max(0.0);
        let start_y = content_top + ((avail_h - block_h) / 2.0).max(0.0);

        // -- Status area -------------------------------------------------------
        let mut y = start_y;
        if let Some((name, size_text, text_w, badge_w)) = &badge {
            let badge_rect = Rect::from_min_size(
                pos2(area.center().x - *badge_w / 2.0, y),
                vec2(*badge_w, badge_h),
            );
            widgets::fill_stroke(
                painter,
                badge_rect,
                8.0,
                p.bg_section,
                Stroke::new(1.0, p.border_primary),
            );
            let icon_rect = Rect::from_center_size(
                pos2(badge_rect.left() + 1.0 + 10.4 + 8.0, badge_rect.center().y),
                vec2(16.0, 16.0),
            );
            let ext = first.as_ref().map(|(_, _, ext)| ext.as_str()).unwrap_or("");
            icon::paint_file_icon(painter, icon_rect, ext, None, p.text_muted);
            let text_x = badge_rect.left() + 1.0 + 10.4 + 16.0 + 8.0;
            let name_galley = widgets::truncate_styled(painter, name, name_tfmt.clone(), *text_w);
            painter.galley(
                pos2(text_x, badge_rect.top() + 7.4),
                name_galley,
                p.text_primary,
            );
            let size_galley =
                widgets::truncate_styled(painter, size_text, size_tfmt.clone(), *text_w);
            painter.galley(
                pos2(text_x, badge_rect.top() + 7.4 + 16.9),
                size_galley,
                p.text_muted,
            );
        }
        y += badge_h + 16.0 + 8.0;
        painter.galley(
            pos2(area.center().x, y),
            title_galley.clone(),
            p.text_primary,
        );
        y += title_galley.size().y + 16.0 - 8.0;
        if let Some(galley) = detail_galley {
            painter.galley(pos2(area.center().x, y), galley, p.text_muted);
        }
        y = start_y + status_h + 20.0;

        // -- Metrics card ------------------------------------------------------
        let card_rect = Rect::from_min_size(
            pos2(area.center().x - card_w / 2.0, y),
            vec2(card_w, card_h),
        );
        let colored_state = matches!(state, RunState::Done | RunState::Error);
        let card_border = if colored_state {
            theme::alpha(bar_color, 0.40)
        } else {
            p.border_primary
        };
        widgets::fill_stroke(
            painter,
            card_rect,
            12.0,
            p.bg_card,
            Stroke::new(1.0, card_border),
        );
        let inner_left = card_rect.left() + 16.0;
        let inner_right = card_rect.right() - 16.0;
        let inner_w = (inner_right - inner_left).max(1.0);
        let info_rect = Rect::from_min_size(
            pos2(inner_left, card_rect.top() + 16.0),
            vec2(inner_w, 56.0),
        );

        // Animated diagonal stripes inside the rounded info box.
        const STRIPE_PERIOD: f32 = 28.284;
        let phase = if state == RunState::Running {
            (self.time / 0.8).rem_euclid(1.0) as f32 * STRIPE_PERIOD
        } else {
            0.0
        };
        let info_poly = rounded_rect_polygon(info_rect, 8.0);
        painter.add(Shape::convex_polygon(
            info_poly.clone(),
            p.bg_card,
            Stroke::NONE,
        ));
        paint_stripes(painter, &info_poly, info_rect, p.bg_section, phase);
        if pct > 0.0 {
            let limit = info_rect.left() + info_rect.width() * pct;
            let slice = Rect::from_min_max(
                info_rect.min,
                pos2(limit.max(info_rect.left() + 0.01), info_rect.bottom()),
            );
            let slice_poly = rounded_rect_polygon(slice, 8.0);
            let prog_poly = clip_polygon(&info_poly, &slice_poly);
            if prog_poly.len() >= 3 {
                painter.add(Shape::convex_polygon(
                    prog_poly.clone(),
                    theme::alpha(bar_color, 0.30),
                    Stroke::NONE,
                ));
                paint_stripes(painter, &prog_poly, info_rect, bar_color, phase);
            }
        }
        widgets::outline(painter, info_rect, 8.0, Stroke::new(1.0, card_border));

        // From -> To pills.
        let pill_fmt = widgets::fmt_ls(
            theme::font(Weight::Bold, 14.72),
            p.text_primary,
            0.02 * 14.72,
            None,
        );
        let pill_metrics = |format: &Option<CatalogFormat>| -> Option<(f32, Arc<egui::Galley>)> {
            format.as_ref().map(|format| {
                let galley = painter.layout_job(LayoutJob::single_section(
                    format!(".{}", format.ext_upper()),
                    pill_fmt.clone(),
                ));
                let w = (12.0 * 2.0 + 2.0 + 18.0 + 7.2 + galley.size().x).max(132.0);
                (w, galley)
            })
        };
        let from_m = pill_metrics(&from_format);
        let to_m = pill_metrics(&to_format);
        let fw = from_m.as_ref().map(|m| m.0).unwrap_or(0.0);
        let tw = to_m.as_ref().map(|m| m.0).unwrap_or(0.0);
        let gap_arrow = 13.6;
        let arrow_w = 24.0;
        let parts = match (&from_m, &to_m) {
            (Some(_), Some(_)) => fw + gap_arrow + arrow_w + gap_arrow + tw,
            (Some(_), None) => fw + gap_arrow + arrow_w,
            (None, Some(_)) => arrow_w + gap_arrow + tw,
            (None, None) => arrow_w,
        };
        let mut px = info_rect.center().x - parts / 2.0;
        let py = info_rect.center().y - 19.0;
        let paint_pill = |pill: Rect,
                          galley: &Arc<egui::Galley>,
                          format: &Option<CatalogFormat>,
                          painter: &Painter| {
            widgets::fill_stroke(
                painter,
                pill,
                8.0,
                p.bg_section,
                Stroke::new(1.0, p.border_primary),
            );
            let content_w = 18.0 + 7.2 + galley.size().x;
            let sx = pill.center().x - content_w / 2.0;
            let icon_rect =
                Rect::from_center_size(pos2(sx + 9.0, pill.center().y), vec2(18.0, 18.0));
            if let Some(format) = format {
                icon::paint_file_icon(
                    painter,
                    icon_rect,
                    &format.format.extension,
                    Some(&format.format.category),
                    p.text_primary,
                );
            }
            painter.galley(
                pos2(sx + 18.0 + 7.2, pill.center().y - galley.size().y / 2.0),
                galley.clone(),
                p.text_primary,
            );
        };
        if let Some((w, galley)) = &from_m {
            let pill = Rect::from_min_size(pos2(px, py), vec2(*w, 38.0));
            paint_pill(pill, galley, &from_format, painter);
            px += fw + gap_arrow;
        }
        let arrow_rect = Rect::from_center_size(
            pos2(px + arrow_w / 2.0, info_rect.center().y),
            vec2(24.0, 24.0),
        );
        icon::paint_icon(painter, Icon::ArrowRight, arrow_rect, p.text_muted);
        px += arrow_w + gap_arrow;
        if let Some((w, galley)) = &to_m {
            let pill = Rect::from_min_size(pos2(px, py), vec2(*w, 38.0));
            paint_pill(pill, galley, &to_format, painter);
        }
        // Black arrow overlay clipped to the filled progress width.
        if pct > 0.0 {
            let limit = info_rect.left() + info_rect.width() * pct;
            if limit > arrow_rect.center().x - 12.0 {
                let fill_clip = Rect::from_min_max(info_rect.min, pos2(limit, info_rect.bottom()))
                    .intersect(clip);
                let g = painter.with_clip_rect(fill_clip);
                icon::paint_icon(&g, Icon::ArrowRight, arrow_rect, Color32::BLACK);
            }
        }

        // -- Logs --------------------------------------------------------------
        let logs_rect = Rect::from_min_size(
            pos2(inner_left, info_rect.bottom() + 28.0),
            vec2(inner_w, 120.0),
        );
        widgets::fill(painter, logs_rect, 8.0, p.bg_section);
        let logs_inner = Rect::from_min_max(
            pos2(logs_rect.left() + 12.0, logs_rect.top() + 8.0),
            pos2(logs_rect.right() - 12.0, logs_rect.bottom() - 8.0),
        );
        let mono = theme::mono(12.0);
        let mono_time = theme::mono(11.2);
        struct LogRow {
            plugin: Option<Arc<egui::Galley>>,
            message: Arc<egui::Galley>,
            time: Arc<egui::Galley>,
            plugin_w: f32,
            height: f32,
            color: Color32,
        }
        let mut log_rows: Vec<LogRow> = Vec::new();
        let mut logs_content_h = 0.0_f32;
        for log in &logs {
            let color = match log.level {
                LogLevel::Warn => p.warning,
                LogLevel::Error => p.danger,
                LogLevel::Debug => p.text_muted,
                LogLevel::Info => p.text_primary,
            };
            let plugin = log.plugin.map(|plugin| {
                painter.layout_no_wrap(format!("[{plugin}]"), mono.clone(), p.log_plugin)
            });
            let plugin_w = plugin.as_ref().map(|g| g.size().x + 6.4).unwrap_or(0.0);
            let time =
                painter.layout_no_wrap(log.timestamp.clone(), mono_time.clone(), p.text_muted);
            let avail = (logs_inner.width() - plugin_w - time.size().x - 8.0).max(40.0);
            let msg_fmt = widgets::fmt_ls(mono.clone(), color, 0.0, Some(15.6));
            let message = widgets::layout_styled(painter, &log.message, msg_fmt, avail);
            let height = message.size().y.max(15.6) + 3.2;
            logs_content_h += height;
            log_rows.push(LogRow {
                plugin,
                message,
                time,
                plugin_w,
                height,
                color,
            });
        }
        if !log_rows.is_empty() {
            logs_content_h += 3.2 * (log_rows.len() as f32 - 1.0);
        }
        let logs_max = (logs_content_h - logs_inner.height()).max(0.0);
        if self.logs_stick_bottom {
            self.logs_scroll = logs_max;
        }
        self.logs_scroll = self.logs_scroll.clamp(0.0, logs_max);
        let logs_scroll = self.logs_scroll;
        if logs.is_empty() {
            let galley =
                painter.layout_no_wrap("No logs available.".to_owned(), mono.clone(), p.text_muted);
            painter.galley(
                pos2(
                    logs_rect.center().x - galley.size().x / 2.0,
                    logs_rect.center().y - galley.size().y / 2.0,
                ),
                galley,
                p.text_muted,
            );
        } else {
            let g = painter.with_clip_rect(logs_inner.intersect(clip));
            let mut ly = logs_inner.top() - logs_scroll;
            for row in &log_rows {
                let row_rect = Rect::from_min_size(
                    pos2(logs_inner.left(), ly),
                    vec2(logs_inner.width(), row.height),
                );
                if row_rect.bottom() >= logs_inner.top() - 2.0
                    && row_rect.top() <= logs_inner.bottom() + 2.0
                {
                    let row_hover = hovered(pointer, logs_rect, row_rect);
                    if row_hover {
                        widgets::fill(&g, row_rect, 4.0, p.bg_card_alt_hover);
                    }
                    let text_y = ly + 1.6;
                    let mut lx = logs_inner.left();
                    if let Some(plugin) = &row.plugin {
                        g.galley(pos2(lx, text_y), plugin.clone(), p.log_plugin);
                        lx += row.plugin_w;
                    }
                    g.galley(pos2(lx, text_y), row.message.clone(), row.color);
                    if row_hover {
                        g.galley(
                            pos2(logs_inner.right() - row.time.size().x, text_y),
                            row.time.clone(),
                            p.text_muted,
                        );
                    }
                }
                ly += row.height + 3.2;
            }
        }
        self.scroll_regions.push(ScrollRegion {
            rect: logs_rect.intersect(clip),
            kind: ScrollKind::Logs,
            max: logs_max,
        });

        // -- Action row --------------------------------------------------------
        let actions_top = logs_rect.bottom() + 12.0;
        let discard_rect =
            Rect::from_min_size(pos2(inner_left, actions_top), vec2(action_h, action_h));
        let discard_hover = hovered(pointer, clip, discard_rect);
        let (d_bg, d_border) = if discard_hover {
            (p.danger_transparent, theme::alpha(p.danger, 0.20))
        } else {
            (p.bg_section, p.border_primary)
        };
        widgets::fill_stroke(painter, discard_rect, 8.0, d_bg, Stroke::new(1.0, d_border));
        icon::paint_icon(
            painter,
            Icon::X,
            Rect::from_center_size(discard_rect.center(), vec2(18.0, 18.0)),
            p.danger,
        );
        self.push_hit(
            clip,
            discard_rect,
            Action::RunDiscard,
            Some("Discard and go back"),
        );

        let pause_w = if state == RunState::Running {
            8.0 + action_h
        } else {
            0.0
        };
        let main_rect = Rect::from_min_max(
            pos2(discard_rect.right() + 8.0, actions_top),
            pos2(inner_right - pause_w, actions_top + action_h),
        );
        let btn_font = theme::font(Weight::SemiBold, 15.2);
        let centered_button_label =
            |painter: &Painter, rect: Rect, label: &str, icon_id: Option<Icon>, color: Color32| {
                let galley = painter.layout_no_wrap(label.to_owned(), btn_font.clone(), color);
                let icon_w = if icon_id.is_some() { 18.0 + 8.0 } else { 0.0 };
                let total = icon_w + galley.size().x;
                let mut x = rect.center().x - total / 2.0;
                if let Some(icon_id) = icon_id {
                    let ir =
                        Rect::from_center_size(pos2(x + 9.0, rect.center().y), vec2(18.0, 18.0));
                    icon::paint_icon(painter, icon_id, ir, color);
                    x += 18.0 + 8.0;
                }
                painter.galley(
                    pos2(x, rect.center().y - galley.size().y / 2.0),
                    galley,
                    color,
                );
            };
        match state {
            RunState::Running => {
                widgets::fill_stroke(
                    painter,
                    main_rect,
                    8.0,
                    p.bg_section,
                    Stroke::new(1.0, p.border_primary),
                );
                let label = format!("Converting. {}%", (pct * 100.0).round() as i32);
                centered_button_label(painter, main_rect, &label, None, p.text_muted);
            }
            RunState::Done => {
                let enabled = count > 0;
                let hover = enabled && hovered(pointer, clip, main_rect);
                let bg = if hover {
                    widgets::brighten(p.success, 1.1)
                } else {
                    p.success
                };
                let (bg, fg) = if enabled {
                    (bg, p.text_on_primary)
                } else {
                    (with_opacity(bg, 0.7), with_opacity(p.text_on_primary, 0.7))
                };
                widgets::fill_stroke(
                    painter,
                    main_rect,
                    8.0,
                    bg,
                    Stroke::new(1.0, Color32::TRANSPARENT),
                );
                let label = format!("Save {}", plural(count));
                centered_button_label(painter, main_rect, &label, Some(Icon::Download), fg);
                if enabled {
                    self.push_hit(clip, main_rect, Action::RunSave, None);
                }
            }
            RunState::Paused => {
                let hover = hovered(pointer, clip, main_rect);
                let bg = if hover {
                    widgets::brighten(p.primary, 1.1)
                } else {
                    p.primary
                };
                widgets::fill_stroke(
                    painter,
                    main_rect,
                    8.0,
                    bg,
                    Stroke::new(1.0, Color32::TRANSPARENT),
                );
                centered_button_label(
                    painter,
                    main_rect,
                    "Resume",
                    Some(Icon::Play),
                    p.text_on_primary,
                );
                self.push_hit(clip, main_rect, Action::RunResume, None);
            }
            RunState::Error => {
                let hover = hovered(pointer, clip, main_rect);
                let bg = if hover {
                    widgets::brighten(p.primary, 1.1)
                } else {
                    p.primary
                };
                widgets::fill_stroke(
                    painter,
                    main_rect,
                    8.0,
                    bg,
                    Stroke::new(1.0, Color32::TRANSPARENT),
                );
                centered_button_label(
                    painter,
                    main_rect,
                    "Try again",
                    Some(Icon::RotateCcw),
                    p.text_on_primary,
                );
                self.push_hit(clip, main_rect, Action::RunTryAgain, None);
            }
        }
        if state == RunState::Running {
            let pause_rect = Rect::from_min_size(
                pos2(inner_right - action_h, actions_top),
                vec2(action_h, action_h),
            );
            let pause_hover = hovered(pointer, clip, pause_rect);
            let (bg, fg) = if pause_hover {
                (p.bg_card_alt_hover, p.text_primary)
            } else {
                (p.bg_section, p.text_muted)
            };
            widgets::fill_stroke(
                painter,
                pause_rect,
                8.0,
                bg,
                Stroke::new(1.0, p.border_primary),
            );
            icon::paint_icon(
                painter,
                Icon::Pause,
                Rect::from_center_size(pause_rect.center(), vec2(18.0, 18.0)),
                fg,
            );
            self.push_hit(clip, pause_rect, Action::RunPause, Some("Pause conversion"));
            ctx.request_repaint();
        }
    }

    // -- drop overlay ---------------------------------------------------------

    fn paint_drop_overlay(&self, painter: &Painter, full: Rect, p: &Palette) {
        painter.rect_filled(full, 0.0, theme::alpha(p.bg_overlay, 0.25));
        let vw = full.width() / 100.0;
        let vh = full.height() / 100.0;
        let card_w = (96.0 * vw).min(1200.0);
        let card_h = (88.0 * vh).min(820.0);
        let card = Rect::from_center_size(full.center(), vec2(card_w, card_h));
        widgets::soft_shadow(painter, card, 20.0, 2.0, 4.0, 0.0, black(0.05));
        widgets::soft_shadow(painter, card, 20.0, 8.0, 24.0, 0.0, black(0.07));
        widgets::fill(painter, card, 20.0, p.bg_card);
        widgets::dashed_rounded_rect(painter, card, 20.0, Stroke::new(3.0, p.primary), 12.0, 8.0);
        let pad = (4.0 * vw).clamp(24.0, 48.0);
        let gap = (1.5 * vw).clamp(8.0, 12.8);
        let inner_w = (card.width() - pad * 2.0).max(1.0);
        let title_size = (2.4 * vw).clamp(24.0, 32.0);
        let sub_size = (1.35 * vw).clamp(15.0, 17.0);
        let title_fmt = widgets::fmt_ls(
            theme::font(Weight::Bold, title_size),
            p.text_primary,
            -0.025 * title_size,
            Some(title_size * 1.15),
        );
        let title_g = wrap_centered(painter, "Drop to upload", title_fmt, inner_w, usize::MAX);
        let sub_fmt = widgets::fmt_ls(
            theme::font(Weight::Medium, sub_size),
            p.text_secondary,
            0.0,
            Some(sub_size * 1.5),
        );
        let sub_g = wrap_centered(
            painter,
            "Release to convert your file",
            sub_fmt,
            inner_w.min(420.0),
            usize::MAX,
        );
        let chip = self.dragged_name.as_ref().map(|name| {
            let chip_font = theme::font(Weight::SemiBold, 13.0);
            let name_w = painter
                .layout_no_wrap(name.clone(), chip_font.clone(), p.text_primary)
                .size()
                .x;
            let chip_max_w = inner_w.min(672.0);
            let text_w = name_w.min((chip_max_w - 37.0).max(20.0));
            let name_g = widgets::truncate_styled(
                painter,
                name,
                widgets::fmt_ls(chip_font, p.text_primary, 0.0, Some(15.6)),
                text_w,
            );
            let chip_w = 1.0 + 14.0 + 14.0 + 8.0 + name_g.size().x + 14.0 + 1.0;
            let chip_h = 15.6 + 16.0 + 2.0;
            (name_g, chip_w, chip_h)
        });
        let total = 48.0
            + 8.0
            + gap
            + title_g.size().y
            + gap
            + sub_g.size().y
            + chip
                .as_ref()
                .map(|(_, _, h)| 12.0 + gap + *h)
                .unwrap_or(0.0);
        let mut y = card.center().y - total / 2.0;
        icon::paint_icon(
            painter,
            Icon::Upload,
            Rect::from_center_size(pos2(card.center().x, y + 24.0), vec2(48.0, 48.0)),
            p.primary,
        );
        y += 48.0 + 8.0 + gap;
        painter.galley(pos2(card.center().x, y), title_g.clone(), p.text_primary);
        y += title_g.size().y + gap;
        painter.galley(pos2(card.center().x, y), sub_g.clone(), p.text_secondary);
        y += sub_g.size().y;
        if let Some((name_g, chip_w, chip_h)) = chip {
            y += 12.0 + gap;
            let chip_rect = Rect::from_min_size(
                pos2(card.center().x - chip_w / 2.0, y),
                vec2(chip_w, chip_h),
            );
            let radius = chip_h / 2.0;
            widgets::fill_stroke(
                painter,
                chip_rect,
                radius,
                p.bg_section,
                Stroke::new(1.0, p.border_secondary),
            );
            icon::paint_icon(
                painter,
                Icon::Upload,
                Rect::from_center_size(
                    pos2(chip_rect.left() + 1.0 + 14.0 + 7.0, chip_rect.center().y),
                    vec2(14.0, 14.0),
                ),
                p.text_primary,
            );
            painter.galley(
                pos2(
                    chip_rect.left() + 1.0 + 14.0 + 14.0 + 8.0,
                    chip_rect.center().y - name_g.size().y / 2.0,
                ),
                name_g,
                p.text_primary,
            );
        }
    }
    // -- popups ---------------------------------------------------------------

    fn paint_popup(
        &mut self,
        _ui: &mut Ui,
        ctx: &egui::Context,
        painter: &Painter,
        full: Rect,
        kind: PopupKind,
        p: &Palette,
    ) {
        let pointer = self.pointer;
        painter.rect_filled(full, 0.0, black(0.50));
        self.push_hit(full, full, Action::PopupDismiss, None);
        let max_content_w = 446.0_f32.min((full.width() - 98.0).max(120.0));
        let btn_font = theme::font(Weight::Bold, 13.6);

        match kind {
            PopupKind::Invalid => {
                let h1_font = theme::font(Weight::ExtraBold, 19.2);
                let h1_text = "Invalid selection";
                let h1 =
                    painter.layout_no_wrap(h1_text.to_owned(), h1_font.clone(), p.text_primary);
                let p_font = theme::font(Weight::Regular, 13.6);
                let p_text = "All input files must be of the same type.";
                let p_nat = painter
                    .layout_no_wrap(p_text.to_owned(), p_font.clone(), p.text_secondary)
                    .size()
                    .x;
                let content_w = h1.size().x.max(p_nat).min(max_content_w).max(120.0);
                let p_fmt = widgets::fmt_ls(p_font, p.text_secondary, 0.0, Some(21.76));
                let p_galley = widgets::layout_styled(painter, p_text, p_fmt, content_w);
                let btn_text =
                    painter.layout_no_wrap("OK".to_owned(), btn_font.clone(), p.text_on_primary);
                let btn_w = (content_w * 0.30).max(btn_text.size().x + 19.2 * 2.0);
                let btn_h = btn_text.size().y + 8.8 * 2.0;
                let content_h = h1.size().y + 12.0 + p_galley.size().y + 20.0 + btn_h;
                let card =
                    Rect::from_center_size(full.center(), vec2(content_w + 66.0, content_h + 58.0));
                widgets::soft_shadow(painter, card, 14.0, 20.0, 60.0, 0.0, black(0.15));
                widgets::fill_stroke(
                    painter,
                    card,
                    14.0,
                    p.bg_card,
                    Stroke::new(1.0, p.border_primary),
                );
                self.push_hit(full, card, Action::Noop, None);
                let x = card.left() + 33.0;
                let mut y = card.top() + 29.0;
                let h1_fmt = widgets::fmt_ls(h1_font, p.text_primary, 0.0, Some(24.96));
                painter.galley(
                    pos2(x, y),
                    painter.layout_job(LayoutJob::single_section(h1_text.to_owned(), h1_fmt)),
                    p.text_primary,
                );
                y += h1.size().y + 12.0;
                painter.galley(pos2(x, y), p_galley.clone(), p.text_secondary);
                y += p_galley.size().y + 20.0;
                let btn_rect =
                    Rect::from_min_size(pos2(card.center().x - btn_w / 2.0, y), vec2(btn_w, btn_h));
                let hover = hovered(pointer, full, btn_rect);
                widgets::fill(
                    painter,
                    btn_rect,
                    8.0,
                    if hover {
                        theme::mix(p.primary, p.bg_card, 0.1)
                    } else {
                        p.primary
                    },
                );
                painter.galley(
                    pos2(
                        btn_rect.center().x - btn_text.size().x / 2.0,
                        btn_rect.center().y - btn_text.size().y / 2.0,
                    ),
                    btn_text,
                    p.text_on_primary,
                );
                self.push_hit(full, btn_rect, Action::ConfirmPopup, None);
            }
            PopupKind::Help => {
                let content_w = max_content_w;
                let h1_fmt = widgets::fmt_ls(
                    theme::font(Weight::ExtraBold, 19.2),
                    p.text_primary,
                    0.0,
                    Some(24.96),
                );
                let sub_fmt = widgets::fmt_ls(
                    theme::font(Weight::SemiBold, 13.6),
                    p.primary,
                    0.0,
                    Some(21.76),
                );
                let h2_fmt = widgets::fmt_ls(
                    theme::font(Weight::Bold, 15.2),
                    p.text_primary,
                    0.0,
                    Some(19.5),
                );
                let p_fmt = widgets::fmt_ls(
                    theme::font(Weight::Regular, 13.6),
                    p.text_secondary,
                    0.0,
                    Some(21.76),
                );
                let li_fmt = widgets::fmt_ls(
                    theme::font(Weight::Regular, 13.6),
                    p.text_secondary,
                    0.0,
                    Some(23.12),
                );
                let strong_fmt = widgets::fmt_ls(
                    theme::font(Weight::Bold, 13.6),
                    p.text_secondary,
                    0.0,
                    Some(23.12),
                );

                let mut ops: Vec<(Arc<egui::Galley>, f32, f32, Color32)> = Vec::new();
                let mut link_rel: Option<Rect> = None;
                let mut y = 0.0_f32;

                let h1 = painter.layout_job(LayoutJob::single_section(
                    icon::BRAND_NAME.to_owned(),
                    h1_fmt,
                ));
                let h1_h = h1.size().y;
                ops.push((h1, 0.0, y, p.text_primary));
                y += h1_h + 8.0;

                let sub = widgets::layout_styled(
                    painter,
                    "Truly universal on-device file converter.",
                    sub_fmt,
                    content_w,
                );
                let sub_h = sub.size().y;
                ops.push((sub, 0.0, y, p.primary));
                y += sub_h + 8.0;

                // Why use this?
                y += 4.0;
                let h2a = painter.layout_job(LayoutJob::single_section(
                    "Why use this?".to_owned(),
                    h2_fmt.clone(),
                ));
                let h2a_h = h2a.size().y;
                ops.push((h2a, 0.0, y, p.text_primary));
                y += h2a_h + 4.0;
                let p1 = widgets::layout_styled(
                    painter,
                    "Most online converters require uploading your files to some server, which is terrible for privacy. This app runs entirely in your browser. Your files never leave your device.",
                    p_fmt.clone(),
                    content_w,
                );
                let p1_h = p1.size().y;
                ops.push((p1, 0.0, y, p.text_secondary));
                y += p1_h + 6.0;
                let mut p2_job = LayoutJob::default();
                p2_job.wrap = eframe::egui::epaint::text::TextWrapping {
                    max_width: content_w,
                    ..Default::default()
                };
                p2_job.append(
                    "Other tools also force you to stay within one medium, which is super lame. What if you ",
                    0.0,
                    p_fmt.clone(),
                );
                p2_job.append(
                    "really",
                    0.0,
                    TextFormat {
                        italics: true,
                        ..p_fmt.clone()
                    },
                );
                p2_job.append(
                    " need to convert an AVI video to a PDF document? Try to find an online tool for that, I dare you.",
                    0.0,
                    p_fmt.clone(),
                );
                let p2 = painter.layout_job(p2_job);
                let p2_h = p2.size().y;
                ops.push((p2, 0.0, y, p.text_secondary));
                y += p2_h + 6.0;
                let link_fmt = widgets::fmt_ls(
                    theme::font(Weight::Regular, 13.6),
                    p.primary,
                    0.0,
                    Some(21.76),
                );
                let link = widgets::layout_styled(
                    painter,
                    "Click here for a more in-depth video.",
                    link_fmt,
                    content_w,
                );
                let link_size = link.size();
                link_rel = Some(Rect::from_min_size(pos2(0.0, y), link_size));
                ops.push((link, 0.0, y, p.primary));
                y += link_size.y + 8.0 + 4.0;

                // How to use
                let h2b = painter.layout_job(LayoutJob::single_section(
                    "How to use".to_owned(),
                    h2_fmt.clone(),
                ));
                let h2b_h = h2b.size().y;
                ops.push((h2b, 0.0, y, p.text_primary));
                y += h2b_h + 4.0;
                let marker_font = theme::font(Weight::Regular, 13.6);
                let mut add_item = |marker: &str, galley: Arc<egui::Galley>, y: &mut f32| {
                    let marker_g = painter.layout_no_wrap(
                        marker.to_owned(),
                        marker_font.clone(),
                        p.text_secondary,
                    );
                    let item_h = galley.size().y;
                    ops.push((galley, 20.0, *y, p.text_secondary));
                    ops.push((marker_g, 8.0, *y, p.text_secondary));
                    *y += item_h + 4.0;
                };
                let item_fmt = widgets::fmt_ls(
                    theme::font(Weight::Regular, 13.6),
                    p.text_secondary,
                    0.0,
                    Some(23.12),
                );
                let li1 = widgets::layout_styled(
                    painter,
                    "Select your file(s) by clicking, pasting, or dragging-and-dropping.",
                    item_fmt.clone(),
                    content_w - 20.0,
                );
                add_item("1.", li1, &mut y);
                let li2 = widgets::layout_styled(
                    painter,
                    "Confirm the input format (usually auto-detected).",
                    item_fmt.clone(),
                    content_w - 20.0,
                );
                add_item("2.", li2, &mut y);
                let li3 = widgets::layout_styled(
                    painter,
                    "Choose your desired output format.",
                    item_fmt.clone(),
                    content_w - 20.0,
                );
                add_item("3.", li3, &mut y);
                let mut li4_job = LayoutJob::default();
                li4_job.wrap = eframe::egui::epaint::text::TextWrapping {
                    max_width: content_w - 20.0,
                    ..Default::default()
                };
                li4_job.append("Click ", 0.0, li_fmt.clone());
                li4_job.append("Convert", 0.0, strong_fmt.clone());
                li4_job.append(" and wait for the result.", 0.0, li_fmt);
                let li4 = painter.layout_job(li4_job);
                add_item("4.", li4, &mut y);
                y += 8.0 + 4.0;

                // Advanced mode
                let h2c = painter.layout_job(LayoutJob::single_section(
                    "Advanced mode".to_owned(),
                    h2_fmt,
                ));
                let h2c_h = h2c.size().y;
                ops.push((h2c, 0.0, y, p.text_primary));
                y += h2c_h + 4.0;
                let p4 = widgets::layout_styled(
                    painter,
                    "Advanced mode lets you select which handler to use for each format. Use it when you need fine-grained control over which tool handles the conversion.",
                    p_fmt,
                    content_w,
                );
                let p4_h = p4.size().y;
                ops.push((p4, 0.0, y, p.text_secondary));
                y += p4_h;
                let content_h = y;

                let btn_text = painter.layout_no_wrap(
                    "Got it".to_owned(),
                    btn_font.clone(),
                    p.text_on_primary,
                );
                let btn_w = (content_w * 0.30).max(btn_text.size().x + 19.2 * 2.0);
                let btn_h = btn_text.size().y + 8.8 * 2.0;
                let card = Rect::from_center_size(
                    full.center(),
                    vec2(content_w + 66.0, content_h + 20.0 + btn_h + 58.0),
                );
                widgets::soft_shadow(painter, card, 14.0, 20.0, 60.0, 0.0, black(0.15));
                widgets::fill_stroke(
                    painter,
                    card,
                    14.0,
                    p.bg_card,
                    Stroke::new(1.0, p.border_primary),
                );
                self.push_hit(full, card, Action::Noop, None);
                let cx = card.left() + 33.0;
                let cy = card.top() + 29.0;
                for (galley, rx, ry, color) in ops {
                    painter.galley(pos2(cx + rx, cy + ry), galley, color);
                }
                if let Some(rel) = link_rel {
                    let link_abs =
                        Rect::from_min_size(pos2(cx + rel.left(), cy + rel.top()), rel.size());
                    let uy = link_abs.bottom() - 4.0;
                    painter.line_segment(
                        [pos2(link_abs.left(), uy), pos2(link_abs.right(), uy)],
                        Stroke::new(1.0, p.primary),
                    );
                    self.push_hit(full, link_abs, Action::LinkHelpVideo, None);
                }
                let btn_rect = Rect::from_min_size(
                    pos2(card.center().x - btn_w / 2.0, cy + content_h + 20.0),
                    vec2(btn_w, btn_h),
                );
                let hover = hovered(pointer, full, btn_rect);
                widgets::fill(
                    painter,
                    btn_rect,
                    8.0,
                    if hover {
                        theme::mix(p.primary, p.bg_card, 0.1)
                    } else {
                        p.primary
                    },
                );
                painter.galley(
                    pos2(
                        btn_rect.center().x - btn_text.size().x / 2.0,
                        btn_rect.center().y - btn_text.size().y / 2.0,
                    ),
                    btn_text,
                    p.text_on_primary,
                );
                self.push_hit(full, btn_rect, Action::ConfirmPopup, None);
            }
            PopupKind::Settings => {
                let card_w = (full.width() - 32.0).clamp(200.0, 704.0);
                let card_h = (full.height() - 32.0).clamp(200.0, 576.0);
                let card = Rect::from_center_size(full.center(), vec2(card_w, card_h));
                widgets::soft_shadow(painter, card, 14.0, 20.0, 60.0, 0.0, black(0.15));
                widgets::fill_stroke(
                    painter,
                    card,
                    14.0,
                    p.bg_card,
                    Stroke::new(1.0, p.border_primary),
                );
                self.push_hit(full, card, Action::Noop, None);
                let left = card.left() + 33.0;
                let right = card.right() - 33.0;
                let top = card.top() + 29.0;
                let bottom = card.bottom() - 25.0;
                let content_w = (right - left).max(1.0);

                let done_text =
                    painter.layout_no_wrap("Done".to_owned(), btn_font.clone(), p.text_on_primary);
                let done_w = (content_w * 0.30).max(done_text.size().x + 19.2 * 2.0);
                let done_h = done_text.size().y + 8.8 * 2.0;
                let done_rect = Rect::from_min_size(
                    pos2(card.center().x - done_w / 2.0, bottom - done_h),
                    vec2(done_w, done_h),
                );
                let content_rect = Rect::from_min_max(
                    pos2(left, top),
                    pos2(right, (done_rect.top() - 20.0).max(top + 1.0)),
                );

                let h1_fmt = widgets::fmt_ls(
                    theme::font(Weight::ExtraBold, 19.2),
                    p.text_primary,
                    0.0,
                    Some(24.96),
                );
                let h1 = painter
                    .layout_job(LayoutJob::single_section("App settings".to_owned(), h1_fmt));
                let h2_fmt = widgets::fmt_ls(
                    theme::font(Weight::Bold, 12.0),
                    p.text_secondary,
                    0.06 * 12.0,
                    None,
                );
                let h2 =
                    painter.layout_job(LayoutJob::single_section("GENERAL".to_owned(), h2_fmt));
                let row_desc_fmt = widgets::fmt_ls(
                    theme::font(Weight::Regular, 12.8),
                    p.text_secondary,
                    0.0,
                    None,
                );
                let row_title_font = theme::font(Weight::SemiBold, 14.4);
                let row1_title = painter.layout_no_wrap(
                    "Dark mode".to_owned(),
                    row_title_font.clone(),
                    p.text_primary,
                );
                let row1_title_h = row1_title.size().y;
                let row1_desc = widgets::layout_styled(
                    painter,
                    "Use the dark color theme.",
                    row_desc_fmt.clone(),
                    (content_w - 86.0).max(40.0),
                );
                let row1_h = 30.0 + (row1_title_h + 2.4 + row1_desc.size().y).max(20.0);
                let row2_title = painter.layout_no_wrap(
                    "On-device conversion".to_owned(),
                    row_title_font,
                    p.text_primary,
                );
                let row2_title_h = row2_title.size().y;
                let stats = format!(
                    "{} Rust handlers · {} output formats · {} input formats",
                    self.catalog.handler_count,
                    self.catalog.to.len(),
                    self.catalog.from.len()
                );
                let row2_desc = widgets::layout_styled(
                    painter,
                    &stats,
                    row_desc_fmt,
                    (content_w - 34.0).max(40.0),
                );
                let row2_h = 30.0 + (row2_title_h + 2.4 + row2_desc.size().y).max(20.0);

                let content_total = h1.size().y + 20.0 + h2.size().y + 8.0 + row1_h + 8.0 + row2_h;
                let max_scroll = (content_total - content_rect.height()).max(0.0);
                self.popup_scroll = self.popup_scroll.clamp(0.0, max_scroll);
                let scroll = self.popup_scroll;
                let g = painter.with_clip_rect(content_rect.intersect(full));
                let mut y = content_rect.top() - scroll;
                let h1_h = h1.size().y;
                g.galley(pos2(left, y), h1, p.text_primary);
                y += h1_h + 20.0;
                let h2_h = h2.size().y;
                g.galley(pos2(left, y), h2, p.text_secondary);
                y += h2_h + 8.0;

                let row1_rect = Rect::from_min_size(pos2(left, y), vec2(content_w, row1_h));
                widgets::fill_stroke(
                    &g,
                    row1_rect,
                    10.0,
                    p.bg_card_alt,
                    Stroke::new(1.0, p.border_primary),
                );
                let tx = row1_rect.left() + 17.0;
                let ty = row1_rect.top() + 15.0;
                let row1_desc_h = row1_desc.size().y;
                g.galley(pos2(tx, ty), row1_title, p.text_primary);
                g.galley(
                    pos2(tx, ty + row1_title_h + 2.4),
                    row1_desc,
                    p.text_secondary,
                );
                let sw_rect = Rect::from_min_size(
                    pos2(row1_rect.right() - 17.0 - 36.0, row1_rect.center().y - 10.0),
                    vec2(36.0, 20.0),
                );
                let target = if self.dark { 1.0 } else { 0.0 };
                let t = ctx
                    .animate_value_with_time(Id::new("dark_mode_switch"), target, 0.15)
                    .clamp(0.0, 1.0);
                widgets::fill(
                    &g,
                    sw_rect,
                    10.0,
                    theme::mix(p.border_secondary, p.primary, t),
                );
                g.circle_filled(
                    pos2(sw_rect.left() + 2.0 + 8.0 + t * 16.0, sw_rect.center().y),
                    8.0,
                    Color32::WHITE,
                );
                self.push_hit(content_rect, row1_rect, Action::ToggleDarkMode, None);
                y += row1_h + 8.0;

                let row2_rect = Rect::from_min_size(pos2(left, y), vec2(content_w, row2_h));
                widgets::fill_stroke(
                    &g,
                    row2_rect,
                    10.0,
                    p.bg_card_alt,
                    Stroke::new(1.0, p.border_primary),
                );
                let tx2 = row2_rect.left() + 17.0;
                let ty2 = row2_rect.top() + 15.0;
                g.galley(pos2(tx2, ty2), row2_title, p.text_primary);
                g.galley(
                    pos2(tx2, ty2 + row2_title_h + 2.4),
                    row2_desc,
                    p.text_secondary,
                );
                let _ = (row1_desc_h, row2_h);

                if max_scroll > 0.0 {
                    let h = content_rect.height();
                    let thumb_h = (h * (h / content_total)).clamp(24.0, h);
                    let travel = (h - thumb_h).max(0.0);
                    let thumb_y = content_rect.top() + (scroll / max_scroll) * travel;
                    widgets::fill(
                        painter,
                        Rect::from_min_size(pos2(card.right() - 18.0, thumb_y), vec2(6.0, thumb_h)),
                        3.0,
                        theme::alpha(p.text_muted, 0.40),
                    );
                }
                self.scroll_regions.push(ScrollRegion {
                    rect: content_rect,
                    kind: ScrollKind::Popup,
                    max: max_scroll,
                });

                let done_hover = hovered(pointer, full, done_rect);
                widgets::fill(
                    painter,
                    done_rect,
                    8.0,
                    if done_hover {
                        theme::mix(p.primary, p.bg_card, 0.1)
                    } else {
                        p.primary
                    },
                );
                painter.galley(
                    pos2(
                        done_rect.center().x - done_text.size().x / 2.0,
                        done_rect.center().y - done_text.size().y / 2.0,
                    ),
                    done_text,
                    p.text_on_primary,
                );
                self.push_hit(full, done_rect, Action::ConfirmPopup, None);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Geometry + striped fill helpers
// ---------------------------------------------------------------------------

/// Convex polygon approximating a rounded rectangle (clockwise in screen space).
fn rounded_rect_polygon(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    let steps = 6;
    let mut pts = Vec::with_capacity(4 * (steps + 1));
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -90.0_f32),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0_f32),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0_f32),
        (pos2(rect.left() + r, rect.top() + r), 180.0_f32),
    ];
    for (center, start_deg) in corners {
        for i in 0..=steps {
            let a = (start_deg + 90.0 * i as f32 / steps as f32).to_radians();
            pts.push(pos2(center.x + r * a.cos(), center.y + r * a.sin()));
        }
    }
    pts
}

/// Sutherland–Hodgman clipping of `subject` against a convex polygon `clip`.
fn clip_polygon(subject: &[Pos2], clip: &[Pos2]) -> Vec<Pos2> {
    if subject.is_empty() || clip.len() < 3 {
        return Vec::new();
    }
    let mut area = 0.0_f32;
    for i in 0..clip.len() {
        let a = clip[i];
        let b = clip[(i + 1) % clip.len()];
        area += a.x * b.y - b.x * a.y;
    }
    let orient = if area >= 0.0 { 1.0_f32 } else { -1.0_f32 };
    let mut output: Vec<Pos2> = subject.to_vec();
    for i in 0..clip.len() {
        if output.is_empty() {
            break;
        }
        let a = clip[i];
        let b = clip[(i + 1) % clip.len()];
        let side = |pt: Pos2| -> f32 {
            ((b.x - a.x) * (pt.y - a.y) - (b.y - a.y) * (pt.x - a.x)) * orient
        };
        let input = output;
        output = Vec::with_capacity(input.len() + 2);
        for j in 0..input.len() {
            let cur = input[j];
            let prev = input[(j + input.len() - 1) % input.len()];
            let dc = side(cur);
            let dp = side(prev);
            let cur_in = dc >= -1e-4;
            let prev_in = dp >= -1e-4;
            if cur_in {
                if !prev_in {
                    let t = dp / (dp - dc);
                    output.push(pos2(
                        prev.x + (cur.x - prev.x) * t,
                        prev.y + (cur.y - prev.y) * t,
                    ));
                }
                output.push(cur);
            } else if prev_in {
                let t = dp / (dp - dc);
                output.push(pos2(
                    prev.x + (cur.x - prev.x) * t,
                    prev.y + (cur.y - prev.y) * t,
                ));
            }
        }
    }
    output
}

/// Paints `/`-direction diagonal stripes clipped to a convex polygon.
///
/// Matches `repeating-linear-gradient(-45deg, color 0 10px, transparent 10px 20px)`
/// with `background-size: 28.284px` scrolling right by one tile every 0.8s.
fn paint_stripes(
    painter: &Painter,
    clip_poly: &[Pos2],
    bounds: Rect,
    color: Color32,
    phase_x: f32,
) {
    const PERIOD: f32 = 28.284;
    const WIDTH: f32 = 14.142;
    if clip_poly.len() < 3 || color.a() == 0 {
        return;
    }
    let min_v = bounds.left() + bounds.top() - phase_x;
    let max_v = bounds.right() + bounds.bottom() - phase_x;
    let k0 = ((min_v - WIDTH) / PERIOD).floor() as i32 - 1;
    let k1 = (max_v / PERIOD).ceil() as i32 + 1;
    let margin = bounds.height() + 40.0;
    let xa = bounds.left() - margin;
    let xb = bounds.right() + margin;
    for k in k0..=k1 {
        let c0 = k as f32 * PERIOD;
        let c1 = c0 + WIDTH;
        let band = vec![
            pos2(xa, c0 + phase_x - xa),
            pos2(xb, c0 + phase_x - xb),
            pos2(xb, c1 + phase_x - xb),
            pos2(xa, c1 + phase_x - xa),
        ];
        let clipped = clip_polygon(&band, clip_poly);
        if clipped.len() >= 3 {
            painter.add(Shape::convex_polygon(clipped, color, Stroke::NONE));
        }
    }
}

fn wrap_centered(
    painter: &Painter,
    text: &str,
    format: TextFormat,
    max_width: f32,
    max_rows: usize,
) -> Arc<egui::Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap = eframe::egui::epaint::text::TextWrapping {
        max_width: max_width.max(1.0),
        max_rows,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    job.halign = Align::Center;
    painter.layout_job(job)
}
