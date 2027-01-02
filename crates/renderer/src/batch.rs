//! Ordered, device-independent 2D instances. Positions are in pixels, with y increasing downwards.
//!
//! A solid, a stroke or a soft glow uses one rounded box. Circles, rings and capsules are special cases,
//! so a GPU backend can draw a whole layer in a single instanced draw without a tessellation pass. A five-pointed
//! star has a negative corner radius (D825). Sprites keep the same stride and draw order as shapes.

/// Number of consecutive floats for one instance. See [`Batch::data`] for the layout.
pub const STRIDE: usize = 12;

/// Maximum width and height of a sprite atlas. Each source axis fits exactly in a 24-bit float mantissa.
pub const ATLAS_EDGE: u32 = 4096;

/// A source rectangle in pixels, measured from the atlas's upper-left corner.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Region {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// How sharp a [`Batch::star`] is, as the backends' star distance takes it: with this value the inner corners lie
/// 0.45 of the way from the center to the points, as in the SVG pictures. A backend reads the negated corner
/// radius as this number.
pub const STAR_SHARPNESS: f64 = 3.0725;

/// How far from the center a star's inner corners are, as a share of its points' distance.
pub const STAR_INNER: f64 = 0.45;

/// Shape tag for a solid triangle. The first six floats hold a vertex and two edge vectors.
pub const TRIANGLE: f64 = -1.0;

/// Hard bound on transient instance data per batch, including for malformed or very dense charts.
pub const MAX_INSTANCES: usize = 65_536;

/// A point in screen pixels.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Point(pub f64, pub f64);

impl Point {
    /// Reflect across the center of the viewport on the selected axes.
    #[must_use]
    pub fn mirrored(self, [w, h]: [f64; 2], [x, y]: [bool; 2]) -> Self {
        Self(if x { w - self.0 } else { self.0 }, if y { h - self.1 } else { self.1 })
    }

    /// Translate in screen coordinates.
    #[must_use]
    pub fn offset(self, x: f64, y: f64) -> Self {
        Self(self.0 + x, self.1 + y)
    }

    /// Translate in local coordinates rotated clockwise by `degrees`.
    #[must_use]
    pub fn turned(self, degrees: f64, x: f64, y: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        self.offset(x * cos - y * sin, x * sin + y * cos)
    }
}

/// Unpremultiplied sRGB paint with a separate opacity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paint {
    rgb: [u8; 3],
    opacity: f64,
    stroke: f64,
}

impl Paint {
    /// An opaque sRGB fill.
    pub const fn rgb(rgb: [u8; 3]) -> Self {
        Self {
            rgb,
            opacity: 1.0,
            stroke: 0.0,
        }
    }

    /// An opaque fill from the low 24 bits, red first.
    pub const fn hex(value: u32) -> Self {
        let [_, r, g, b] = value.to_be_bytes();
        Self::rgb([r, g, b])
    }

    /// Multiply the current opacity by a factor between 0 and 1.
    #[must_use]
    pub fn fade(mut self, opacity: f64) -> Self {
        self.opacity *= opacity.clamp(0.0, 1.0);
        self
    }

    /// Stroke inside the shape. The thickness is in pixels.
    #[must_use]
    pub fn stroke(mut self, thickness: f64) -> Self {
        self.stroke = thickness.max(0.0);
        self
    }

    /// Fade from the center to transparent at the edges.
    #[must_use]
    pub fn glow(mut self) -> Self {
        self.stroke = -1.0;
        self
    }

    /// Increase opacity quadratically from the local top edge to full strength at the bottom.
    /// The gradient follows the shape across rotations and reflections.
    #[must_use]
    pub fn fade_up(mut self) -> Self {
        self.stroke = -2.0;
        self
    }

    /// Brighten and wash out toward middle gray by `amount` from 0 to 1, as MajdataPlay makes a Break shine: each
    /// channel is multiplied by 1 + 0.65 × `amount`, then drawn toward 0.5 by 0.55 × `amount`.
    #[must_use]
    pub fn shine(mut self, amount: f64) -> Self {
        let amount = amount.clamp(0.0, 1.0);
        let (gain, contrast) = (1.0 + 0.65 * amount, 1.0 - 0.55 * amount);
        self.rgb = self.rgb.map(|channel| {
            let lit = f64::from(channel) / 255.0 * gain;
            ((0.5 + (lit - 0.5) * contrast).clamp(0.0, 1.0) * 255.0).round() as u8
        });
        self
    }
}

/// A reusable draw list, in back-to-front order.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Batch {
    data: Vec<f32>,
    truncated: bool,
}

impl Batch {
    /// Start a new frame, reusing the allocation.
    pub fn clear(&mut self) {
        self.data.clear();
        self.truncated = false;
    }

    /// Three four-float attributes per instance, in this order.
    ///
    /// 1. Center x and y, cosine and sine of the clockwise angle.
    /// 2. Half width and half height, corner radius, stroke thickness (0 for fill, -1 for glow,
    ///    -2 for a quadratic fade from bottom to top). With radius [`TRIANGLE`], the first six floats
    ///    instead hold the origin and two edge vectors of a filled triangle. A different negative corner
    ///    radius marks a five-pointed star pointing up, whose half width is the distance to its points and whose
    ///    negated radius is [`STAR_SHARPNESS`]. For a sprite the last two values are instead
    ///    `-4 - x - (width - 1) * 4096` and `y + (height - 1) * 4096` in source pixels. A vertically
    ///    mirrored sprite stores `-1 - value` for the second coordinate.
    /// 3. Red, green, blue and alpha in the range 0 to 1. A sprite with negative alpha
    ///    samples the chart atlas instead of the skin atlas, using the magnitude as opacity.
    pub fn data(&self) -> &[f32] {
        &self.data
    }

    /// Number of instances to draw.
    pub fn instances(&self) -> usize {
        self.data.len() / STRIDE
    }

    /// Reflect the instances beginning at `first` about the center of the viewport on the selected axes.
    /// Leaves draw order, atlas selection and any preceding stationary layers unchanged.
    pub fn mirror(&mut self, first: usize, viewport: [f64; 2], [x, y]: [bool; 2]) {
        if !(x || y) || !viewport.iter().all(|&v| v > 0.0 && v <= f64::from(f32::MAX) / 2.0) {
            return;
        }
        let [w, h] = viewport.map(|v| v as f32);
        for row in self.data.as_chunks_mut::<STRIDE>().0.iter_mut().skip(first) {
            if x {
                row[0] = (w - row[0]).min(f32::MAX);
            }
            if y {
                row[1] = (h - row[1]).min(f32::MAX);
            }
            if row[6] == TRIANGLE as f32 {
                for vector in row[2..6].as_chunks_mut::<2>().0 {
                    if x {
                        vector[0] = -vector[0];
                    }
                    if y {
                        vector[1] = -vector[1];
                    }
                }
                continue;
            }
            // Reflect the rotated local x axis. For an odd reflection the y axis reverses
            // relative to it. Sprites carry that sign in V. Other shapes, including stars,
            // are symmetric about local y, so reverse local x instead to preserve the tip.
            let sprite = row[6] <= -4.0;
            if sprite && x != y {
                row[7] = -1.0 - row[7];
            }
            let (flip_cos, flip_sin) = if sprite { (x, y) } else { (y, x) };
            if flip_cos {
                row[2] = -row[2];
            }
            if flip_sin {
                row[3] = -row[3];
            }
        }
    }

    /// Whether the budget was reached and one or more shapes were omitted.
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// A box with the given outer dimensions, rotated clockwise in degrees about its center.
    pub fn rect(&mut self, center: Point, size: [f64; 2], degrees: f64, radius: f64, paint: Paint) {
        let [w, h] = size.map(|n| n * 0.5);
        self.push(center, [w, h], degrees, radius.clamp(0.0, w.min(h).max(0.0)), paint);
    }

    /// A five-pointed star with its points `radius` from `center`, turned clockwise in degrees from pointing up.
    /// With stroked paint the band lies inside its edge, at the same width all the way round.
    pub fn star(&mut self, center: Point, radius: f64, degrees: f64, paint: Paint) {
        self.push(center, [radius; 2], degrees, -STAR_SHARPNESS, paint);
    }

    /// Place a tinted image in the same stream as surrounding shapes. Stroke and glow are ignored.
    /// Negative destination dimensions mirror the corresponding axes. Zero-sized or out-of-range
    /// regions are omitted. The host binds a skin atlas and an optional chart atlas.
    pub fn sprite(&mut self, center: Point, size: [f64; 2], degrees: f64, region: Region, mut paint: Paint) {
        let axis = |start: u32, length: u32| {
            // Pack start and length on the *same* axis. The bound on their sum leaves room for
            // the marker even with a full 4096-pixel image, without rounding the encoded integer.
            (length > 0 && start.saturating_add(length) <= ATLAS_EDGE)
                .then(|| f64::from(start + (length - 1) * ATLAS_EDGE))
        };
        if let (Some(u), Some(v)) = (axis(region.x, region.width), axis(region.y, region.height)) {
            // A horizontal mirror is a half turn plus a vertical mirror. Reuse the same sign bit
            // for all four combinations without sacrificing a coordinate bit in a full atlas.
            let mirror_x = size[0] < 0.0;
            let turn = if mirror_x { degrees + 180.0 } else { degrees };
            paint.stroke = if (size[1] < 0.0) != mirror_x { -1.0 - v } else { v };
            self.push(center, size.map(|v| v.abs() * 0.5), turn, -4.0 - u, paint);
        }
    }

    /// Draw a sprite from the chart's own atlas. A negative target width mirrors it horizontally.
    pub fn chart_sprite(&mut self, center: Point, [w, h]: [f64; 2], degrees: f64, region: Region, paint: Paint) {
        let before = self.data.len();
        self.sprite(center, [w, h], degrees, region, paint);
        if self.data.len() > before {
            self.data[before + STRIDE - 1] *= -1.0;
        }
    }

    fn push(&mut self, center: Point, [w, h]: [f64; 2], degrees: f64, radius: f64, paint: Paint) {
        if w <= 0.0 || h <= 0.0 || paint.opacity <= 0.0 {
            return;
        }
        let (sin, cos) = degrees.to_radians().sin_cos();
        self.record(center, [cos, sin, w, h], radius, paint);
    }

    /// A filled triangle. Contiguous triangles with a shared apex can form a solid fan without
    /// blending their interior edges twice. Stroke and glow are ignored.
    pub fn triangle(&mut self, a: Point, b: Point, c: Point, mut paint: Paint) {
        let edges = [b.0 - a.0, b.1 - a.1, c.0 - a.0, c.1 - a.1];
        if paint.opacity <= 0.0 || edges[0] * edges[3] == edges[1] * edges[2] {
            return;
        }
        paint.stroke = 0.0;
        self.record(a, edges, TRIANGLE, paint);
    }

    fn record(&mut self, p: Point, [x, y, w, h]: [f64; 4], radius: f64, paint: Paint) {
        if self.instances() >= MAX_INSTANCES {
            self.truncated = true;
            return;
        }
        let [r, g, b] = paint.rgb.map(|n| f64::from(n) / 255.0);
        let instance = [p.0, p.1, x, y, w, h, radius, paint.stroke, r, g, b, paint.opacity].map(|n| n as f32);
        if instance.iter().all(|n| n.is_finite()) {
            self.data.extend_from_slice(&instance);
        }
    }

    /// An outer circle or, with stroked paint, an annulus.
    pub fn circle(&mut self, center: Point, radius: f64, paint: Paint) {
        self.rect(center, [radius * 2.0; 2], 0.0, radius, paint);
    }

    /// A line with round caps centered at its endpoints.
    pub fn line(&mut self, a: Point, b: Point, width: f64, paint: Paint) {
        let (x, y) = (b.0 - a.0, b.1 - a.1);
        let center = a.offset(x * 0.5, y * 0.5);
        self.rect(
            center,
            [x.hypot(y) + width, width],
            y.atan2(x).to_degrees(),
            width * 0.5,
            paint,
        );
    }

    /// An arc with round ends. Angles are clockwise from the right in degrees, given as start and sweep.
    pub fn arc(&mut self, center: Point, radius: f64, angles: [f64; 2], width: f64, paint: Paint) {
        let [start, sweep] = angles;
        let steps = ((sweep.abs() * radius.sqrt() / 36.0).ceil() as usize).min(192);
        let mut previous = center.turned(start, radius, 0.0);
        for i in 1..=steps {
            let next = center.turned(start + sweep * i as f64 / steps as f64, radius, 0.0);
            self.line(previous, next, width, paint);
            previous = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangle_edges_are_relative_and_mirror_with_their_anchor() {
        let mut batch = Batch::default();
        let paint = Paint::hex(0x81aabb).fade(0.25).stroke(2.0);
        let (a, b, c) = (Point(40.0, 20.0), Point(30.0, 10.0), Point(70.0, 22.0));
        batch.triangle(a, b, c, paint);
        batch.triangle(a, a, c, paint);
        batch.triangle(a, b, Point(f64::NAN, 1.0), paint);
        batch.triangle(a, b, c, paint.fade(0.0));
        assert_eq!(batch.instances(), 1);
        assert_eq!(&batch.data()[..8], &[40.0, 20.0, -10.0, -10.0, 30.0, 2.0, -1.0, 0.0]);
        assert_eq!(batch.data()[11], 0.25);
        batch.mirror(0, [100.0, 90.0], [true, false]);
        assert_eq!(&batch.data()[..6], &[60.0, 20.0, 10.0, -10.0, -30.0, 2.0]);
        batch.mirror(0, [100.0, 90.0], [false, true]);
        assert_eq!(&batch.data()[..6], &[60.0, 70.0, 10.0, 10.0, -30.0, -2.0]);
    }

    #[test]
    fn mirroring_applies_in_screen_space_without_modifying_prior_layers_or_source_pixels() {
        let mut batch = Batch::default();
        let paint = Paint::hex(0x336699).fade(0.25);
        let center = Point(127.0, 205.0);
        let region = Region {
            x: 0,
            y: 4095,
            width: 4096,
            height: 1,
        };
        batch.circle(center, 2.0, paint);
        batch.star(center, 4.0, 30.0, paint);
        batch.sprite(center, [80.0, -24.0], 30.0, region, paint);
        batch.chart_sprite(center, [-80.0, -24.0], -40.0, region, paint);
        let original = batch.clone();
        let size = [1000.0, 800.0];
        for x in [false, true] {
            for y in [false, true] {
                let axes = [x, y];
                batch.mirror(1, size, axes);
                let rows = batch.data().as_chunks::<STRIDE>().0;
                let before = original.data().as_chunks::<STRIDE>().0;
                assert_eq!(rows[0], before[0]);
                let Point(cx, cy) = center.mirrored(size, axes);
                let sx = if x { -1.0 } else { 1.0 };
                let sy = if y { -1.0 } else { 1.0 };
                for (after, old) in rows[1..].iter().zip(&before[1..]) {
                    assert_eq!([after[0], after[1]], [cx as f32, cy as f32]);
                    assert_eq!(&after[4..7], &old[4..7]);
                    assert_eq!(&after[8..], &old[8..]);
                    if old[6] <= -4.0 {
                        assert_eq!([after[2], after[3]], [old[2] * sx, old[3] * sy]);
                        assert_eq!(after[7], if x == y { old[7] } else { -1.0 - old[7] });
                    } else {
                        assert_eq!([after[2], after[3]], [old[2] * sy, old[3] * sx]);
                        assert_eq!(after[7], old[7]);
                    }
                }
                batch.mirror(1, size, axes);
                assert_eq!(batch, original);
            }
        }
        batch.mirror(usize::MAX, size, [true; 2]);
        batch.mirror(0, [f64::NAN, 1.0], [true; 2]);
        assert_eq!(batch, original);
    }

    #[test]
    fn atlas_rectangles_keep_their_exact_pixel_edges_and_order() {
        let mut batch = Batch::default();
        let paint = Paint::hex(0x336699);
        let center = Point(10.0, 20.0);
        batch.star(center, 3.0, 0.0, paint);
        let regions = [
            Region {
                x: 0,
                y: 0,
                width: 4096,
                height: 4096,
            },
            Region {
                x: 4095,
                y: 4095,
                width: 1,
                height: 1,
            },
            Region {
                x: 813,
                y: 123,
                width: 2108,
                height: 5,
            },
        ];
        for region in regions {
            batch.sprite(center, [80.0, 24.0], 0.0, region, paint.fade(0.5));
        }
        for width in [0, 2, u32::MAX] {
            batch.sprite(center, [1.0; 2], 0.0, Region { width, ..regions[1] }, paint);
        }
        let instances = batch.data().as_chunks::<STRIDE>().0;
        assert_eq!(instances.len(), 4);
        assert!(instances[0][6] > -4.0);
        for (region, shape) in regions.into_iter().zip(&instances[1..]) {
            let [u, v] = [(-shape[6] - 4.0) as u32, shape[7] as u32];
            assert_eq!([u % 4096, v % 4096], [region.x, region.y]);
            assert_eq!([u / 4096 + 1, v / 4096 + 1], [region.width, region.height]);
            assert_eq!(&shape[4..6], &[40.0, 12.0]);
            assert_eq!(shape[11], 0.5);
        }
    }

    #[test]
    fn both_sprite_sources_support_all_mirrors_and_an_omitted_image_never_changes_the_preceding_alpha() {
        let region = Region {
            x: 0,
            y: 0,
            width: 20,
            height: 5,
        };
        let mut batch = Batch::default();
        let center = Point(200.0, 90.0);
        let paint = Paint::hex(0xffffff).fade(0.25);
        for x in [-1.0, 1.0] {
            for y in [-1.0, 1.0] {
                batch.clear();
                let size = [20.0 * x, 5.0 * y];
                batch.sprite(center, size, 0.0, region, paint);
                batch.chart_sprite(center, size, 0.0, region, paint);
                batch.chart_sprite(center, size, 0.0, region, paint.fade(0.0));
                batch.chart_sprite(center, [0.0, 5.0], 0.0, region, paint);
                let rows = batch.data().as_chunks::<STRIDE>().0;
                assert_eq!(rows.len(), 2);
                assert_eq!(&rows[0][..11], &rows[1][..11]);
                assert_eq!([rows[0][11], rows[1][11]], [0.25, -0.25]);
                assert_eq!(rows[1][2], x as f32, "a half turn reverses the horizontal axis");
                assert_eq!(rows[1][7] < 0.0, x != y);
                assert_eq!(&rows[1][4..6], &[10.0, 2.5]);
            }
        }
    }

    #[test]
    fn a_shining_paint_brightens_then_washes_toward_gray_as_majdataplay_flashes_a_break() {
        let orange = Paint::hex(0xff754e);
        assert_eq!(orange.shine(0.0), orange);
        // At the peak each channel is multiplied by 1.65, then drawn 55 % of the way to middle gray.
        let peak = orange.shine(1.0);
        let expected = [255.0, 117.0, 78.0]
            .map(|c: f64| ((0.5 + ((c / 255.0 * 1.65) - 0.5) * 0.45).clamp(0.0, 1.0) * 255.0).round() as u8);
        assert_eq!(peak.rgb, expected);
        assert_eq!(Paint::hex(0xffffff).shine(1.0).rgb, [255; 3], "white stays white");
        assert!(
            Paint::hex(0x121326).shine(1.0).rgb.iter().all(|&c| c > 0x48),
            "dark lifts toward gray"
        );
        assert_eq!(orange.shine(2.0), peak, "past the peak is the peak");
    }

    #[test]
    fn packed_layout_and_clockwise_rotation_are_stable() {
        let mut batch = Batch::default();
        batch.rect(
            Point(14.0, 30.0),
            [8.0, 6.0],
            90.0,
            25.0,
            Paint::hex(0xff00ff).fade(0.5).stroke(1.0),
        );
        let data = batch.data();
        assert_eq!(data.len(), STRIDE);
        assert_eq!(data[..2], [14.0, 30.0]);
        assert!(data[2].abs() < 0.00001);
        assert_eq!(data[3..], [1.0, 4.0, 3.0, 3.0, 1.0, 1.0, 0.0, 1.0, 0.5]);
    }

    #[test]
    fn invalid_geometry_never_enters_a_gpu_buffer_and_the_budget_resets() {
        let mut batch = Batch::default();
        let paint = Paint::hex(0xffffff);
        for value in [f64::NAN, f64::INFINITY, 1e100] {
            batch.circle(Point(0.0, value), 10.0, paint);
            batch.rect(Point::default(), [value, 4.0], 0.0, 1.0, paint);
        }
        assert_eq!(batch.instances(), 0);
        for _ in 0..=MAX_INSTANCES {
            batch.line(Point::default(), Point(2.0, 4.0), 1.0, paint);
        }
        assert_eq!(batch.instances(), MAX_INSTANCES);
        assert!(batch.is_truncated());
        batch.clear();
        assert!(!batch.is_truncated());
        assert_eq!(batch.instances(), 0);
    }
}
