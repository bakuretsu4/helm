//! A small circular progress ring, used for how full the context window is.

use gpui_kit::*;

/// `fraction` (0..=1) of the circle is drawn in `color`, clockwise from the top, over a full circle in `track`.
pub fn ring(fraction: f32, color: Hsla, track: Hsla, diameter: Pixels) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let width = px(2.2);
            let radius = bounds.size.width.min(bounds.size.height) / 2.0 - width / 2.0;
            let centre = bounds.center();
            let top = point(centre.x, centre.y - radius);
            let at = |turns: f32| {
                let angle = turns * std::f32::consts::TAU;
                point(centre.x + radius * angle.sin(), centre.y - radius * angle.cos())
            };
            let radii = point(radius, radius);
            let mut paint = |path: PathBuilder, color: Hsla| {
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            };

            // The track: two half circles.
            let mut circle = PathBuilder::stroke(width);
            circle.move_to(top);
            circle.arc_to(radii, px(0.), false, true, at(0.5));
            circle.arc_to(radii, px(0.), false, true, top);
            paint(circle, track);

            let fraction = fraction.clamp(0.0, 1.0);
            if fraction > 0.0 {
                let mut arc = PathBuilder::stroke(width);
                arc.move_to(top);
                if fraction >= 0.995 {
                    arc.arc_to(radii, px(0.), false, true, at(0.5));
                    arc.arc_to(radii, px(0.), false, true, top);
                } else {
                    arc.arc_to(radii, px(0.), fraction > 0.5, true, at(fraction));
                }
                paint(arc, color);
            }
        },
    )
    .size(diameter)
}
