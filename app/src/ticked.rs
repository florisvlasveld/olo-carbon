//! Done, with a green tick before the word. The kit's button has a tick only
//! in the colour of its words. It is the default button where it stands, so it
//! has the kit's ring, and Return presses it.

use olo_kit::{
    Bounds, ClickEvent, Element, FontWeight, IntoElement as _, PathBuilder, SharedString, Styled as _, WindowCx, metrics as m, point, px, style, theme,
    widgets::{ControlState, DEFAULT_RING, button_face, control},
};
use olo_theme::{Hue, Palette, Rgba, ThemeMode, readable};

/// How wide the tick is, and the room after it.
const TICK: f32 = 11.0;
const GAP: f32 = 7.0;

/// The green, on this face.
fn green(p: &Palette, face: Rgba) -> Rgba {
    readable(p.hue_text(Hue::Green), face, 3.5)
}

pub fn ticked(id: &'static str, said: SharedString, tip: SharedString, on_click: impl Fn(&ClickEvent, &mut WindowCx) + 'static) -> Element {
    let plain = || style::ui_font(FontWeight::NORMAL);
    let words = f32::from(style::text_width(said.clone(), style::PLAIN_SIZE, plain()));
    let all = TICK + GAP + words;
    let wide = ((all + 2.0 * m::CONTROL_PAD).max(m::BUTTON_MIN_WIDTH) / 2.0).ceil() * 2.0;
    let name = said.clone();
    let drawn = control(id, wide, m::CONTROL_HEIGHT, move |g, b, s: ControlState| {
        let p = theme::palette();
        // The ring, as the kit draws it.
        let ring = px(DEFAULT_RING);
        let outer = style::snap(g, Bounds::from_corners(point(b.left() - ring, b.top() - ring), point(b.right() + ring, b.bottom() + ring)));
        style::fill_rect(g, outer, style::shade(&p, p.panel_background, 1.06));
        let near = if p.mode == ThemeMode::Dark { style::well_rim(&p, 1.3) } else { style::shade(&p, p.panel_background, 1.3) };
        style::bevel(g, outer, near, style::c(p.shine));
        button_face(g, b, s);
        let off = if s.pressed { style::hairline(g) } else { px(0.0) };
        let (x, y) = (style::snap_coord(g, b.center().x - px(all / 2.0)) + off, style::snap_coord(g, b.center().y) + off);
        let mut tick = PathBuilder::stroke(px(2.0));
        tick.move_to(point(x + px(1.0), y + px(0.5)));
        tick.line_to(point(x + px(4.0), y + px(3.5)));
        tick.line_to(point(x + px(10.0), y - px(3.5)));
        if let Ok(tick) = tick.build() {
            g.paint_path(tick, style::c(green(&p, p.button_face(s.pressed, s.hovered).gradient.1)));
        }
        let at = style::label(g, x + px(TICK + GAP), b.center().y + off, style::Align::Left, name.clone(), style::PLAIN_SIZE, plain(), style::c(p.control_text));
        if s.focused {
            style::hline(g, at.left(), at.right(), style::baseline_at(g, b.center().y + off, style::PLAIN_SIZE) + px(2.0), style::c(p.keyboard_navigation));
        }
    });
    drawn.look(said.clone()).focusable().agent("Button", said, None).default_key().tip(tip).on_click(on_click).into_element().mx(px(DEFAULT_RING))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tick_is_seen_in_every_look() {
        for look in olo_theme::looks::THEMES.iter().map(|t| t.id) {
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                let p = olo_theme::looks::palette(look, mode);
                for (pressed, hovered) in [(false, false), (false, true), (true, true)] {
                    let face = p.button_face(pressed, hovered).gradient.1;
                    assert!(olo_theme::contrast(green(&p, face), face) >= 3.4, "{look:?} {mode:?} {pressed} {hovered}");
                }
            }
        }
    }
}
