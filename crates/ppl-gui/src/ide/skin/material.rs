//! Shading primitives for the code-drawn skin: gradients, soft shadows and
//! bevels built from egui's own anti-aliased tessellation.
use egui::{
    Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2,
    epaint::{Mesh, RectShape, TessellationOptions, Tessellator},
};

/// A colour stop: position in `0..=1` along the gradient, and its colour.
pub type Stop = (f32, Color32);

/// Linear interpolation between gradient stops (premultiplied, gamma space).
pub fn sample(stops: &[Stop], t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let Some(first) = stops.first() else {
        return Color32::TRANSPARENT;
    };
    if t <= first.0 {
        return first.1;
    }
    for pair in stops.windows(2) {
        let ((t0, c0), (t1, c1)) = (pair[0], pair[1]);
        if t <= t1 {
            let f = if t1 > t0 { (t - t0) / (t1 - t0) } else { 1.0 };
            return lerp(c0, c1, f);
        }
    }
    stops[stops.len() - 1].1
}

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Scales a colour's brightness, keeping alpha (`f` > 1 brightens).
pub fn shade(c: Color32, f: f32) -> Color32 {
    let s = |x: u8| (x as f32 * f).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(s(c.r()), s(c.g()), s(c.b()), c.a())
}

fn tessellator(painter: &Painter) -> Tessellator {
    Tessellator::new(
        painter.ctx().pixels_per_point(),
        TessellationOptions::default(),
        [1, 1],
        vec![],
    )
}

/// Recolours an anti-aliased white mesh: edge feathering keeps its coverage.
fn recolour(mut mesh: Mesh, colour_at: impl Fn(Pos2) -> Color32) -> Mesh {
    for v in &mut mesh.vertices {
        let coverage = v.color.a() as f32 / 255.0;
        v.color = colour_at(v.pos).gamma_multiply(coverage);
    }
    mesh
}

/// A rounded rectangle filled with a vertical gradient.
pub fn vertical_gradient(painter: &Painter, rect: Rect, radius: f32, stops: &[Stop]) {
    if !rect.is_positive() {
        return;
    }
    let mut mesh = Mesh::default();
    tessellator(painter)
        .tessellate_rect(&RectShape::filled(rect, radius, Color32::WHITE), &mut mesh);
    let mesh = recolour(mesh, |p| {
        sample(stops, (p.y - rect.top()) / rect.height().max(f32::EPSILON))
    });
    painter.add(Shape::mesh(mesh));
}

/// A square-cornered rectangle filled with a left-to-right gradient.
pub fn horizontal_gradient(painter: &Painter, rect: Rect, stops: &[Stop]) {
    if !rect.is_positive() {
        return;
    }
    let mut mesh = Mesh::default();
    tessellator(painter).tessellate_rect(&RectShape::filled(rect, 0.0, Color32::WHITE), &mut mesh);
    let mesh = recolour(mesh, |p| {
        sample(stops, (p.x - rect.left()) / rect.width().max(f32::EPSILON))
    });
    painter.add(Shape::mesh(mesh));
}

/// A circle filled with a linear gradient along `direction` (unit vector).
pub fn circle_gradient(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    direction: Vec2,
    stops: &[Stop],
) {
    if radius <= 0.0 {
        return;
    }
    let mut mesh = Mesh::default();
    tessellator(painter).tessellate_shape(
        Shape::circle_filled(center, radius, Color32::WHITE),
        &mut mesh,
    );
    let dir = direction.normalized();
    let mesh = recolour(mesh, |p| {
        sample(stops, 0.5 + (p - center).dot(dir) / (2.0 * radius))
    });
    painter.add(Shape::mesh(mesh));
}

/// A soft drop shadow under a rounded rectangle.
pub fn shadow(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    offset: Vec2,
    blur: f32,
    colour: Color32,
) {
    if !rect.is_positive() || colour.a() == 0 {
        return;
    }
    painter.add(
        RectShape::filled(rect.translate(offset), radius, colour).with_blur_width(blur.max(0.0)),
    );
}

/// Light from above: a highlight on the top edge and shade on the bottom.
pub fn bevel(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    width: f32,
    light: Color32,
    dark: Color32,
) {
    let inset = width * 0.5;
    let r = radius.max(0.0);
    let top = rect.top() + inset;
    let bottom = rect.bottom() - inset;
    let (left, right) = (rect.left() + r, rect.right() - r);
    if right > left {
        painter.line_segment(
            [Pos2::new(left, top), Pos2::new(right, top)],
            Stroke::new(width, light),
        );
        painter.line_segment(
            [Pos2::new(left, bottom), Pos2::new(right, bottom)],
            Stroke::new(width, dark),
        );
    }
}

/// A filled convex polygon (anti-aliased by egui).
pub fn polygon(painter: &Painter, points: Vec<Pos2>, fill: Color32) {
    if points.len() >= 3 && fill.a() > 0 {
        painter.add(Shape::convex_polygon(points, fill, Stroke::NONE));
    }
}

/// A triangle that fades from `colour` at its first corner to transparent
/// at the other two, for reflections without a visible edge.
pub fn sheen(painter: &Painter, corners: [Pos2; 3], colour: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(corners[0], colour);
    mesh.colored_vertex(corners[1], Color32::TRANSPARENT);
    mesh.colored_vertex(corners[2], Color32::TRANSPARENT);
    mesh.add_triangle(0, 1, 2);
    painter.add(Shape::mesh(mesh));
}

/// A circular sector from `start` to `end` radians (y axis down).
pub fn sector(painter: &Painter, center: Pos2, radius: f32, start: f32, end: f32, fill: Color32) {
    let steps = 24;
    let mut points = Vec::with_capacity(steps + 2);
    points.push(center);
    for i in 0..=steps {
        let a = start + (end - start) * i as f32 / steps as f32;
        points.push(center + Vec2::angled(a) * radius);
    }
    polygon(painter, points, fill);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradient_sampling_clamps_and_interpolates() {
        let stops = [(0.0, Color32::BLACK), (1.0, Color32::WHITE)];
        assert_eq!(sample(&stops, -1.0), Color32::BLACK);
        assert_eq!(sample(&stops, 2.0), Color32::WHITE);
        let mid = sample(&stops, 0.5);
        assert!((127..=128).contains(&mid.r()));
        assert_eq!(sample(&[], 0.5), Color32::TRANSPARENT);
        let three = [
            (0.0, Color32::BLACK),
            (0.25, Color32::WHITE),
            (1.0, Color32::BLACK),
        ];
        assert_eq!(sample(&three, 0.25), Color32::WHITE);
    }

    #[test]
    fn shade_keeps_alpha_and_saturates() {
        let c = Color32::from_rgba_premultiplied(200, 100, 50, 255);
        assert_eq!(
            shade(c, 2.0),
            Color32::from_rgba_premultiplied(255, 200, 100, 255)
        );
        assert_eq!(shade(c, 0.0).a(), 255);
    }
}
