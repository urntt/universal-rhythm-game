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

/// Hard bound on transient instance data per batch, including for malformed or very dense charts.
pub const MAX_INSTANCES: usize = 65_536;

/// A point in screen pixels.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Point(pub f64, pub f64);

impl Point {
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
    /// 2. Half width and half height, corner radius, stroke thickness (0 for fill, -1 for glow). A negative corner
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
        if self.instances() >= MAX_INSTANCES {
            self.truncated = true;
            return;
        }
        let (sin, cos) = degrees.to_radians().sin_cos();
        let [r, g, b] = paint.rgb.map(|n| f64::from(n) / 255.0);
        let instance = [
            center.0,
            center.1,
            cos,
            sin,
            w,
            h,
            radius,
            paint.stroke,
            r,
            g,
            b,
            paint.opacity,
        ]
        .map(|n| n as f32);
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
