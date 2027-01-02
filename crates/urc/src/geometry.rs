//! Approximate positions on the ring playfield.
//!
//! The ring is a unit circle centered at the origin, with `x` to the right and `y` upwards. Keys sit on the
//! circle; key 1 is 22.5 degrees clockwise from the top. These positions are good enough for conversions and
//! previews. They are not the exact geometry of any particular game, which a client defines on its own.

mod outline;
mod timing;

pub use outline::touch_outline;
pub use timing::{SlideSection, SlideTiming, slide_sections};

use std::f64::consts::{PI, TAU};

use crate::ring::{Key, PathStep, SlideSegment, SlideShape, TouchArea, TouchGroup};

/// A point on the ring playfield.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Horizontal position, from -1 (left edge) to 1 (right edge).
    pub x: f64,
    /// Vertical position, from -1 (bottom edge) to 1 (top edge).
    pub y: f64,
}

impl Point {
    /// The center of the ring.
    pub const CENTER: Self = Self { x: 0.0, y: 0.0 };

    /// Returns the point at `radius` from the center and `degrees` clockwise from the top.
    pub fn polar(radius: f64, degrees: f64) -> Self {
        let radians = degrees.to_radians();
        Self {
            x: radius * radians.sin(),
            y: radius * radians.cos(),
        }
    }

    fn lerp(self, other: Self, t: f64) -> Self {
        Self {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
        }
    }

    fn distance(self, other: Self) -> f64 {
        (other.x - self.x).hypot(other.y - self.y)
    }
}

/// Returns the angle of a key in degrees clockwise from the top.
pub fn key_angle(key: Key) -> f64 {
    22.5 + 45.0 * f64::from(key.number() - 1)
}

/// Returns the position of a key on the ring.
pub fn key_position(key: Key) -> Point {
    Point::polar(1.0, key_angle(key))
}

/// Returns the approximate center of a touch area. The point is inside the area as [`touch_area_at`] draws it.
pub fn touch_position(area: TouchArea) -> Point {
    let index = f64::from(area.index().max(1) - 1);
    match area.group() {
        TouchGroup::A => Point::polar(0.8, 22.5 + 45.0 * index),
        TouchGroup::B => Point::polar(0.4, 22.5 + 45.0 * index),
        TouchGroup::C => Point::CENTER,
        TouchGroup::D => Point::polar(0.95, 45.0 * index),
        TouchGroup::E => Point::polar(0.6, 45.0 * index),
    }
}

/// A slide path as a polyline, with a flag for shapes that are only roughly approximated.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    /// The corners of the polyline, from the start key to the end key.
    pub points: Vec<Point>,
    /// `true` when the polyline stands for more than it shows: a fan (Simai `w`) is the straight line to its end key,
    /// without the lines to the keys on either side. Every other shape follows MajdataPlay's star paths (D300, D303).
    pub approximate: bool,
}

impl Path {
    /// Returns the total length of the polyline.
    pub fn length(&self) -> f64 {
        self.points.windows(2).map(|pair| pair[0].distance(pair[1])).sum()
    }

    /// Returns the point at `fraction` (0 to 1) of the way along the path, by length.
    pub fn point_at(&self, fraction: f64) -> Point {
        self.forward()(fraction)
    }

    /// Divide the path into `steps` equal distances and yield (fraction, point) including both ends.
    /// Zero steps yield just the start. Empty paths stay at the center.
    ///
    /// Walks the segments in order, using constant extra space and time linear in vertices plus samples.
    pub fn samples(&self, steps: u32) -> impl Iterator<Item = (f64, Point)> + '_ {
        let mut point = self.forward();
        (0..=steps).map(move |step| {
            let fraction = f64::from(step) / f64::from(steps.max(1));
            (fraction, point(fraction))
        })
    }

    /// The caller supplies nondecreasing fractions. Keep absolute distances so a skipped vertex or
    /// repeated coordinate cannot shift later samples. Random access uses a fresh cursor.
    fn forward(&self) -> impl FnMut(f64) -> Point + '_ {
        let first = self.points.first().copied().unwrap_or(Point::CENTER);
        let last = self.points.last().copied().unwrap_or(first);
        let length = self.length();
        let mut segments = self.points.windows(2).filter_map(|pair| {
            let distance = pair[0].distance(pair[1]);
            (distance > 0.0).then_some((pair[0], pair[1], distance))
        });
        let mut segment = segments.next();
        let mut offset = 0.0;
        move |fraction| {
            if fraction <= 0.0 || length <= 0.0 {
                return first;
            }
            if fraction >= 1.0 {
                return last;
            }
            let target = fraction * length;
            while let Some((start, end, distance)) = segment {
                if target <= offset + distance {
                    return start.lerp(end, ((target - offset) / distance).clamp(0.0, 1.0));
                }
                offset += distance;
                segment = segments.next();
            }
            last
        }
    }
}

fn arc_points(start: Key, end: Key, clockwise: bool, radius: f64) -> Vec<Point> {
    let steps = if clockwise {
        start.clockwise_distance(end)
    } else {
        end.clockwise_distance(start)
    };
    let steps = if steps == 0 { 8 } else { steps };
    let direction = if clockwise { 1.0 } else { -1.0 };
    let samples = u32::from(steps) * 4;
    (0..=samples)
        .map(|i| {
            let angle = key_angle(start) + direction * 45.0 * f64::from(steps) * f64::from(i) / f64::from(samples);
            Point::polar(radius, angle)
        })
        .collect()
}

/// The contact paths of one Slide track, in the order the ring judges them.
///
/// A final Simai fan (`w`) needs three contacts, ending one key before the target, at the target
/// and one key after it. Earlier fans follow only the center. Ordinary paths borrow the original
/// segments to avoid copying large custom paths when opening a preview.
pub fn slide_contact_lines(
    segments: &[SlideSegment],
) -> impl ExactSizeIterator<Item = std::borrow::Cow<'_, [SlideSegment]>> {
    use std::borrow::Cow;

    let final_fan = segments.last().is_some_and(|s| s.shape == SlideShape::Fan);
    let has_fan = final_fan || segments.iter().any(|s| s.shape == SlideShape::Fan);
    let offsets: &[i32] = if final_fan { &[-1, 0, 1] } else { &[0] };
    offsets.iter().map(move |&steps| {
        if !has_fan {
            return Cow::Borrowed(segments);
        }
        let mut line = segments.to_vec();
        for segment in &mut line {
            if segment.shape == SlideShape::Fan {
                segment.shape = SlideShape::Straight;
            }
        }
        if steps != 0
            && let Some(end) = line.last_mut()
        {
            end.end = end.end.rotate(steps);
        }
        Cow::Owned(line)
    })
}

/// Builds the path of a slide that starts at `start` and follows `segments`.
pub fn slide_path(start: Key, segments: &[SlideSegment]) -> Path {
    slide_path_with_sections(start, segments, |_| {})
}

/// Build the same polyline as [`slide_path`] and report the points of each authored segment
/// in order, including both endpoints. Adjacent slices share the joint. This preserves the
/// distinction between a slide connection and an interior corner or sample of the same curve.
pub fn slide_path_with_sections(start: Key, segments: &[SlideSegment], mut visit: impl FnMut(&[Point])) -> Path {
    let mut points = vec![key_position(start)];
    let mut approximate = false;
    let mut from = start;
    for segment in segments {
        let first = points.len() - 1;
        let end = key_position(segment.end);
        match &segment.shape {
            SlideShape::Straight | SlideShape::Fan => points.push(end),
            SlideShape::Arc { clockwise } => {
                points.extend(arc_points(from, segment.end, *clockwise, 1.0).into_iter().skip(1))
            }
            SlideShape::ThroughCenter => points.extend([Point::CENTER, end]),
            SlideShape::ViaKey => {
                if let Some(via) = segment.via {
                    points.push(key_position(via));
                }
                points.push(end);
            }
            SlideShape::CenterLoop { clockwise } => {
                let loop_step = [PathStep::Turn {
                    circle: 0,
                    clockwise: *clockwise,
                }];
                points.extend(
                    code_points(from, &loop_step, segment.end, FULL_TURN)
                        .into_iter()
                        .skip(1),
                );
            }
            SlideShape::WideLoop { clockwise } => {
                let side = if *clockwise { from.rotate(-1) } else { from.rotate(2) };
                let loop_step = [PathStep::Turn {
                    circle: side.number(),
                    clockwise: *clockwise,
                }];
                points.extend(
                    code_points(from, &loop_step, segment.end, WIDE_LOOP_MIN_TURN)
                        .into_iter()
                        .skip(1),
                );
            }
            SlideShape::Zigzag { mirrored } => {
                let (first, second) = if *mirrored { (2, -2) } else { (-2, 2) };
                for corner in [first, second] {
                    if let Ok(area) = TouchArea::new(TouchGroup::B, from.rotate(corner).number()) {
                        points.push(code_node(area));
                    }
                }
                points.push(end);
            }
            SlideShape::Code { steps } => {
                points.extend(code_points(from, steps, segment.end, FULL_TURN).into_iter().skip(1));
            }
        }
        if matches!(segment.shape, SlideShape::Fan) {
            approximate = true;
        }
        visit(&points[first..]);
        from = segment.end;
    }
    Path { points, approximate }
}

/// How far a node may be from a Slide Code circle and still count as on it. MajdataPlay allows 0.1 of a judgment
/// line radius of 4.8.
const ON_CIRCLE_TOLERANCE: f64 = 0.1 / 4.8;
/// The smallest turn around a circle, in radians: a turn that would end where it starts goes once around, as in
/// MajdataPlay (`1p6` goes once around the center circle, and so does Slide Code `1Q9K1` around the judgment line).
/// MajdataPlay counts angles within 0.002 radians as the same.
const FULL_TURN: f64 = 0.002;
/// The smallest turn of a `pp` or `qq` loop, in radians: one that would turn less goes once more around, as
/// MajdataPlay's star paths do (from key 1, `1pp4` turns 50° more than a full circle and `1pp3` 126°).
const WIDE_LOOP_MIN_TURN: f64 = PI / 2.0;
/// The largest angle between two points of a sampled arc, in radians.
const ARC_STEP: f64 = PI / 36.0;
/// How far ahead of a side circle's direction a path joins the judgment line, in radians.
const TRANSFER_ANGLE: f64 = PI / 4.0;

/// The circle that joins side circle `side` to the judgment line for a path leaving `side` the given way, with the
/// angles where it touches the side circle and the judgment line.
///
/// As in MajdataPlay, the joining circle touches both from inside and meets the judgment line [`TRANSFER_ANGLE`]
/// past the side circle's direction, so the path turns smoothly from one to the other. A path coming the other way,
/// from the judgment line onto the side circle, uses the circle for leaving the opposite way.
fn transfer_circle(side: Circle, clockwise: bool) -> (Circle, f64, f64) {
    // In the triangle of the ring's center, the side circle's center and the joining circle's center, the sides are
    // `b`, `s` and `a - s`, with the angle `TRANSFER_ANGLE` between `b` and `a - s`; the law of cosines gives `s`.
    let b = side_circle_radius();
    let a = 1.0 - b;
    let cos = TRANSFER_ANGLE.cos();
    let s = (a * a + b * b - 2.0 * a * b * cos) / (2.0 * a - 2.0 * b * cos);
    let side_turn = ((s * s + b * b - (a - s) * (a - s)) / (2.0 * b * s)).acos();
    let direction = side.center.y.atan2(side.center.x);
    let sign = if clockwise { -1.0 } else { 1.0 };
    let edge_angle = direction + sign * TRANSFER_ANGLE;
    let joining = Circle {
        center: Point {
            x: (a - s) * edge_angle.cos(),
            y: (a - s) * edge_angle.sin(),
        },
        radius: b + s,
    };
    (joining, direction - sign * side_turn, edge_angle)
}

/// A circle of a Slide Code path.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Circle {
    center: Point,
    radius: f64,
}

impl Circle {
    /// The point at `angle` radians, counterclockwise from the right as in mathematics.
    fn at(self, angle: f64) -> Point {
        Point {
            x: self.center.x + self.radius * angle.cos(),
            y: self.center.y + self.radius * angle.sin(),
        }
    }

    fn angle_of(self, point: Point) -> f64 {
        (point.y - self.center.y).atan2(point.x - self.center.x)
    }

    /// How far `point` is outside the circle; negative inside.
    fn outside(self, point: Point) -> f64 {
        self.center.distance(point) - self.radius
    }
}

/// The distance of the Slide Code `B` nodes from the center: √2 − 1.
fn b_node_radius() -> f64 {
    std::f64::consts::SQRT_2 - 1.0
}

/// The radius of Slide Code circles 1 to 8, which is also the distance of their centers from the center.
fn side_circle_radius() -> f64 {
    (PI / 8.0).cos() / 2.0
}

/// Returns the position of a Slide Code node: `A` areas are keys on the judgment line, `B` areas lie at radius
/// √2 − 1, and anything else is the center.
pub fn code_node(area: TouchArea) -> Point {
    let angle = 22.5 + 45.0 * f64::from(area.index().max(1) - 1);
    match area.group() {
        TouchGroup::A => Point::polar(1.0, angle),
        TouchGroup::B => Point::polar(b_node_radius(), angle),
        _ => Point::CENTER,
    }
}

fn code_circle(number: u8) -> Circle {
    match number {
        0 => Circle {
            center: Point::CENTER,
            radius: (3.0 * PI / 8.0).cos(),
        },
        1..=8 => Circle {
            center: Point::polar(side_circle_radius(), 45.0 * f64::from(number - 1)),
            radius: side_circle_radius(),
        },
        _ => Circle {
            center: Point::CENTER,
            radius: 1.0,
        },
    }
}

/// The direction of travel at `angle` on a circle.
fn heading(angle: f64, clockwise: bool) -> Point {
    let sign = if clockwise { -1.0 } else { 1.0 };
    Point {
        x: -sign * angle.sin(),
        y: sign * angle.cos(),
    }
}

fn dot(a: Point, b: Point) -> f64 {
    a.x * b.x + a.y * b.y
}

fn minus(a: Point, b: Point) -> Point {
    Point {
        x: a.x - b.x,
        y: a.y - b.y,
    }
}

/// The angle of the point where a line from or to `point` touches `circle`. `leaving` picks the point where a path
/// moving around the circle leaves toward `point`; otherwise the point where a path from `point` joins the circle.
fn tangent_angle(circle: Circle, point: Point, clockwise: bool, leaving: bool) -> f64 {
    let distance = circle.center.distance(point).max(circle.radius);
    let base = circle.angle_of(point);
    let spread = (circle.radius / distance).clamp(-1.0, 1.0).acos();
    let fits = |angle: f64| {
        let along = minus(point, circle.at(angle));
        let along = if leaving { along } else { minus(Point::CENTER, along) };
        dot(along, heading(angle, clockwise))
    };
    let (first, second) = (base + spread, base - spread);
    if fits(first) >= fits(second) { first } else { second }
}

/// Samples the arc from `from` to `to` (radians), going the given way. An arc that would turn less than
/// `min_turn` radians goes once more around the circle. The start point is not included.
fn arc(circle: Circle, from: f64, to: f64, clockwise: bool, min_turn: f64) -> Vec<Point> {
    let mut sweep = if clockwise { from - to } else { to - from }.rem_euclid(TAU);
    if sweep < min_turn {
        sweep += TAU;
    }
    let sign = if clockwise { -1.0 } else { 1.0 };
    // Rounding errors must not add a sample to an arc of a whole number of steps (`1p5` turns exactly 45°), or the
    // same path would be sampled differently when the ring is turned.
    let samples = (sweep / ARC_STEP - 1e-9).ceil().max(1.0) as u32;
    (1..=samples)
        .map(|i| circle.at(from + sign * sweep * f64::from(i) / f64::from(samples)))
        .collect()
}

/// A command of a Slide Code path, with the start and end keys turned into nodes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Command {
    Node(Point),
    Turn(u8, bool),
}

fn commands(start: Key, steps: &[PathStep], end: Key) -> Vec<Command> {
    let mut commands = vec![Command::Node(key_position(start))];
    commands.extend(steps.iter().map(|step| match *step {
        PathStep::Node { area } => Command::Node(code_node(area)),
        PathStep::Turn { circle, clockwise } => Command::Turn(circle, clockwise),
    }));
    commands.push(Command::Node(key_position(end)));
    commands
}

/// Builds the polyline of a Slide Code segment.
///
/// A path joins a circle along the line that touches it, goes around it, and leaves along the line that touches it
/// toward the next node or circle, as in MajdataPlay. Between the judgment line and a side circle it follows the
/// circle that touches both (see [`transfer_circle`]). A turn that leaves toward a node after less than `min_turn`
/// radians goes once more around its circle, and so does any other turn of less than [`FULL_TURN`].
fn code_points(start: Key, steps: &[PathStep], end: Key, min_turn: f64) -> Vec<Point> {
    let commands = commands(start, steps, end);
    let mut points = vec![key_position(start)];
    // The angle of the current position on the circle of the last turn.
    let mut angle = 0.0;
    for pair in commands.windows(2) {
        let position = points.last().copied().unwrap_or(Point::CENTER);
        match (pair[0], pair[1]) {
            (Command::Node(_), Command::Node(target)) => {
                if position.distance(target) > 1e-9 {
                    points.push(target);
                }
            }
            (Command::Node(_), Command::Turn(number, clockwise)) => {
                let circle = code_circle(number);
                if circle.outside(position).abs() <= ON_CIRCLE_TOLERANCE || circle.outside(position) < 0.0 {
                    angle = circle.angle_of(position);
                } else {
                    angle = tangent_angle(circle, position, clockwise, false);
                    points.push(circle.at(angle));
                }
            }
            (Command::Turn(number, clockwise), Command::Node(target)) => {
                let circle = code_circle(number);
                if circle.outside(target).abs() <= ON_CIRCLE_TOLERANCE {
                    points.extend(arc(circle, angle, circle.angle_of(target), clockwise, min_turn));
                } else {
                    let leave = tangent_angle(circle, target, clockwise, true);
                    points.extend(arc(circle, angle, leave, clockwise, min_turn));
                }
                if points.last().is_none_or(|last| last.distance(target) > 1e-9) {
                    points.push(target);
                }
            }
            (Command::Turn(from, clockwise), Command::Turn(to, _)) => {
                let (first, second) = (code_circle(from), code_circle(to));
                if from == to {
                    points.extend(arc(first, angle, angle, clockwise, FULL_TURN));
                } else if to == PathStep::MAX_CIRCLE {
                    let (joining, side_angle, edge_angle) = transfer_circle(first, clockwise);
                    points.extend(arc(first, angle, side_angle, clockwise, FULL_TURN));
                    points.extend(arc(joining, side_angle, edge_angle, clockwise, FULL_TURN));
                    angle = edge_angle;
                } else if from == PathStep::MAX_CIRCLE {
                    let (joining, side_angle, edge_angle) = transfer_circle(second, !clockwise);
                    points.extend(arc(first, angle, edge_angle, clockwise, 0.0));
                    points.extend(arc(joining, edge_angle, side_angle, clockwise, FULL_TURN));
                    angle = side_angle;
                } else {
                    let (leave, join) = external_tangent(first, second, clockwise);
                    points.extend(arc(first, angle, leave, clockwise, FULL_TURN));
                    points.push(second.at(join));
                    angle = join;
                }
            }
        }
    }
    points
}

/// The angles where the line that leaves `first` and joins `second`, both travelled the same way, touches them.
fn external_tangent(first: Circle, second: Circle, clockwise: bool) -> (f64, f64) {
    let between = minus(second.center, first.center);
    let distance = (between.x).hypot(between.y);
    if distance <= (first.radius - second.radius).abs() {
        let angle = first.angle_of(second.center);
        return (angle, angle);
    }
    let base = between.y.atan2(between.x);
    let spread = ((first.radius - second.radius) / distance).clamp(-1.0, 1.0).acos();
    let fits = |normal: f64| dot(minus(second.at(normal), first.at(normal)), heading(normal, clockwise));
    let normal = if fits(base + spread) >= fits(base - spread) {
        base + spread
    } else {
        base - spread
    };
    (normal, normal)
}

/// Describes the first step of a Slide Code segment that MajSimai cannot draw, or returns `None` when it can.
///
/// A node may not be one that does not exist, a path may not join or leave a circle from a node strictly inside it,
/// a counterclockwise turn may not directly follow a clockwise one or the other way round, circles 0 and 9 may
/// not follow each other, and a path that only names its start point, such as `1A1K1`, does not move, which
/// MajdataPlay refuses (D822).
pub fn code_problem(start: Key, steps: &[PathStep], end: Key) -> Option<String> {
    if let Some(step) = steps.iter().find(|step| !step.is_valid()) {
        return Some(match step {
            PathStep::Node { area } => format!("`{area}` is not a node of a Slide Code path"),
            PathStep::Turn { circle, .. } => format!("there is no circle {circle}"),
        });
    }
    let commands = commands(start, steps, end);
    for pair in commands.windows(2) {
        match (pair[0], pair[1]) {
            (Command::Node(node), Command::Turn(number, _)) | (Command::Turn(number, _), Command::Node(node))
                if code_circle(number).outside(node) < -ON_CIRCLE_TOLERANCE =>
            {
                return Some(format!("a node inside circle {number} cannot join or leave it"));
            }
            (Command::Turn(_, first), Command::Turn(_, second)) if first != second => {
                return Some("a turn cannot change direction without passing a node".to_owned());
            }
            (Command::Turn(0, _), Command::Turn(9, _)) | (Command::Turn(9, _), Command::Turn(0, _)) => {
                return Some("circles 0 and 9 cannot follow each other".to_owned());
            }
            _ => {}
        }
    }
    let origin = key_position(start);
    let still = commands.iter().all(|command| match command {
        Command::Node(node) => node.distance(origin) < 1e-6,
        Command::Turn(..) => false,
    });
    still.then(|| "the path never leaves its start key".to_owned())
}

/// A touch area that a slide path passes through, with the stretch of the path inside it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AreaVisit {
    /// The area.
    pub area: TouchArea,
    /// Where the path enters the area, as a fraction of the path's length.
    pub enter: f64,
    /// Where the path leaves the area, as a fraction of the path's length.
    pub leave: f64,
}

/// The radius of the C area, inside which a point is in C.
const C_RADIUS: f64 = 0.25;
/// The radius that separates the B areas from the A areas.
const B_OUTER_RADIUS: f64 = 0.6;
/// The distance from the center of each E area, a diamond on the border of the A and B areas between two keys.
const E_CENTER_RADIUS: f64 = 0.6;
/// Half the diagonals of an E area, along and across its radius.
const E_HALF_DIAGONAL: f64 = 0.15;
/// The radius beyond which a point between two keys is in a D area.
const D_INNER_RADIUS: f64 = 0.85;
/// How many degrees either side of the line between two keys a D area reaches.
const D_HALF_WIDTH: f64 = 8.0;
/// The most distance between two points along a path that are tested when finding the areas it passes through.
const AREA_STEP: f64 = 0.002;
/// Trigonometry and interpolation can place the same boundary point a few ulps to either side on different hosts.
/// Apply the inclusive side of each test within this distance (or angle in degrees), well below a sample step.
const AREA_ROUNDOFF: f64 = 1e-12;

/// Returns the touch area that a point of the playfield is in.
///
/// The areas tile the playfield: C is a circle in the middle, the eight B areas surround it, and the eight A areas
/// lie beyond them out to the edge of the screen, each in the sector of its key. E areas are diamonds on the border
/// of the A and B areas between two keys, and D areas are thin wedges between two A areas near the ring. The sizes
/// are URG's own, chosen so that every standard slide passes the A, B and C areas that MajdataPlay's judge tables
/// list for it; they are not the shapes of any cabinet's touch sensors.
/// A circular boundary belongs to the outer area, a sector edge to the clockwise area. E includes its edges
/// and D excludes them.
pub fn touch_area_at(point: Point) -> TouchArea {
    let radius = point.x.hypot(point.y);
    let make = |group, index: usize| {
        // Indices are always 1 to 8, so the area exists.
        TouchArea::new(group, u8::try_from(index % 8 + 1).unwrap_or(1)).unwrap_or(TouchArea::CENTER)
    };
    if radius < C_RADIUS - AREA_ROUNDOFF {
        return TouchArea::CENTER;
    }
    let degrees = point.x.atan2(point.y).to_degrees().rem_euclid(360.0);
    let border = (degrees / 45.0).round();
    let angle = degrees - 45.0 * border;
    let from_border = angle.to_radians();
    let border = border as usize;
    let along = radius * from_border.cos() - E_CENTER_RADIUS;
    let across = radius * from_border.sin();
    if along.abs() + across.abs() <= E_HALF_DIAGONAL + AREA_ROUNDOFF {
        return make(TouchGroup::E, border);
    }
    let sector = if angle.abs() <= AREA_ROUNDOFF {
        border
    } else {
        (degrees / 45.0) as usize
    };
    if radius < B_OUTER_RADIUS - AREA_ROUNDOFF {
        make(TouchGroup::B, sector)
    } else if radius > D_INNER_RADIUS + AREA_ROUNDOFF && angle.abs() < D_HALF_WIDTH - AREA_ROUNDOFF {
        make(TouchGroup::D, border)
    } else {
        make(TouchGroup::A, sector)
    }
}

/// Returns the A, B and C areas that a path passes through, in order.
///
/// The areas are those of [`touch_area_at`]. Points in D and E areas are skipped, so a path that crosses an E area
/// between two A or B areas goes straight from one to the other, and an area that the path leaves for an E area and
/// then enters again is visited once. With these areas each standard slide passes the areas of MajdataPlay's judge
/// tables: `1-5` passes A1, B1, C, B5 and A5, `1-4` passes A1, B2, B3 and A4, and `2^4` passes A2, A3 and A4. Where
/// those tables accept either of two areas the path runs along their border, and this returns one of them.
pub fn judgment_areas(path: &Path) -> Vec<AreaVisit> {
    // Diameters must always have exactly 1,000 intervals, independent of their rotation.
    let samples = (((path.length() - AREA_ROUNDOFF) / AREA_STEP).ceil() as u32).max(256);
    let mut visits: Vec<AreaVisit> = Vec::new();
    for (fraction, point) in path.samples(samples) {
        let area = touch_area_at(point);
        if matches!(area.group(), TouchGroup::D | TouchGroup::E) {
            continue;
        }
        match visits.last_mut() {
            Some(last) if last.area == area => last.leave = fraction,
            _ => visits.push(AreaVisit {
                area,
                enter: fraction,
                leave: fraction,
            }),
        }
    }
    visits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(number: u8) -> Key {
        Key::new(number).unwrap()
    }

    #[test]
    fn keys_go_clockwise_from_the_top_right() {
        let one = key_position(key(1));
        let three = key_position(key(3));
        assert!(one.x > 0.0 && one.y > 0.0);
        assert!(three.x > 0.0 && three.y < 0.0);
        assert!((key_position(key(5)).x + one.x).abs() < 1e-9);
    }

    #[test]
    fn straight_slide_midpoint() {
        let segments = [SlideSegment {
            shape: SlideShape::Straight,
            end: key(5),
            via: None,
        }];
        let path = slide_path(key(1), &segments);
        let middle = path.point_at(0.5);
        assert!(middle.x.abs() < 1e-9 && middle.y.abs() < 1e-9);
        assert!(!path.approximate);
    }

    #[test]
    fn sampling_handles_repeated_vertices_and_unequal_edges() {
        let origin = Point::CENTER;
        let short = Point { x: 0.25, y: 0.0 };
        let end = Point { x: 0.25, y: 0.75 };
        let path = Path {
            points: vec![origin, origin, short, short, end, end],
            approximate: false,
        };
        let points: Vec<_> = path.samples(4).collect();
        assert_eq!(points[0], (0.0, origin));
        assert_eq!(points[1], (0.25, short));
        assert_eq!(points[2], (0.5, Point { x: 0.25, y: 0.25 }));
        assert_eq!(points[3], (0.75, Point { x: 0.25, y: 0.5 }));
        assert_eq!(points[4], (1.0, end));
        assert_eq!(path.samples(0).collect::<Vec<_>>(), [(0.0, origin)]);
        for points in [vec![], vec![short], vec![end, end]] {
            let start = points.first().copied().unwrap_or(origin);
            let flat = Path {
                points,
                approximate: false,
            };
            assert!(flat.samples(10).all(|(_, point)| point == start));
        }
    }

    proptest::proptest! {
        #[test]
        fn forward_sampling_matches_random_access(
            points in proptest::collection::vec((-16..=16_i32, -16..=16_i32), 0..32),
            steps in 0..100_u32,
        ) {
            let points = points.into_iter().map(|(x,y)| Point {x:f64::from(x),y:f64::from(y)}).collect();
            let path = Path { points, approximate:false };
            let sampled: Vec<_> = path.samples(steps).collect();
            proptest::prop_assert_eq!(sampled.len(), steps as usize + 1);
            for (step, (fraction, point)) in sampled.into_iter().enumerate() {
                proptest::prop_assert_eq!(fraction, step as f64 / f64::from(steps.max(1)));
                proptest::prop_assert_eq!(point, path.point_at(fraction));
            }
        }
    }

    #[test]
    fn full_circle_arc_returns_to_start() {
        let segments = [SlideSegment {
            shape: SlideShape::Arc { clockwise: true },
            end: key(1),
            via: None,
        }];
        let path = slide_path(key(1), &segments);
        assert!((path.length() - std::f64::consts::TAU).abs() < 0.05);
        let last = *path.points.last().unwrap();
        assert!(last.distance(key_position(key(1))) < 1e-9);
    }

    fn areas(start: u8, shape: SlideShape, end: u8) -> Vec<String> {
        let segments = [SlideSegment {
            shape,
            end: key(end),
            via: None,
        }];
        judgment_areas(&slide_path(key(start), &segments))
            .iter()
            .map(|visit| visit.area.to_string())
            .collect()
    }

    #[test]
    fn slides_pass_their_judgment_areas_in_order() {
        assert_eq!(areas(1, SlideShape::Straight, 5), ["A1", "B1", "C", "B5", "A5"]);
        assert_eq!(areas(2, SlideShape::Arc { clockwise: true }, 4), ["A2", "A3", "A4"]);
        assert_eq!(areas(1, SlideShape::ThroughCenter, 3), ["A1", "B1", "C", "B3", "A3"]);
        let visits = judgment_areas(&slide_path(
            key(1),
            &[SlideSegment {
                shape: SlideShape::Straight,
                end: key(5),
                via: None,
            }],
        ));
        assert_eq!(visits[0].enter, 0.0);
        assert_eq!(visits[4].leave, 1.0);
        assert!((visits[2].enter + visits[2].leave - 1.0).abs() < 0.02);
    }

    #[test]
    fn diameter_crossings_keep_the_same_timing_at_every_rotation() {
        // A diameter is exactly 1,000 steps. Samples at both circular boundaries belong to the outer area.
        let expected = [(0.0, 0.2), (0.201, 0.375), (0.376, 0.624), (0.625, 0.799), (0.8, 1.0)];
        for start in 1..=8 {
            let from = key(start);
            let to = from.rotate(4);
            for shape in [SlideShape::Straight, SlideShape::ThroughCenter, SlideShape::Fan] {
                let segment = SlideSegment {
                    shape,
                    end: to,
                    via: None,
                };
                let path = slide_path(from, &[segment]);
                let actual: Vec<_> = judgment_areas(&path).iter().map(|v| (v.enter, v.leave)).collect();
                assert_eq!(actual, expected, "{from:?} to {to:?}");
            }
        }
    }

    #[test]
    fn touch_area_boundaries_have_consistent_owners() {
        for key_number in 1..=8 {
            let angle = key_angle(key(key_number));
            let border = angle - 22.5;
            let group = |radius, degrees| touch_area_at(Point::polar(radius, degrees)).group();
            assert_eq!(group(0.25, angle), TouchGroup::B);
            assert_eq!(group(0.6, angle), TouchGroup::A);
            assert_eq!(group(0.45, border), TouchGroup::E);
            assert_eq!(group(0.75, border), TouchGroup::E);
            assert_eq!(group(0.85, border), TouchGroup::A);
            assert_eq!(group(1.0, border + 8.0), TouchGroup::A);
            assert_eq!(group(1.0, border - 8.0), TouchGroup::A);
            assert_eq!(touch_area_at(Point::polar(0.4, border)).index(), key_number);
            assert_eq!(group(0.25 - 1e-10, angle), TouchGroup::C);
            assert_eq!(group(0.6 - 1e-10, angle), TouchGroup::B);
            assert_eq!(group(0.85 + 1e-10, border), TouchGroup::D);
            assert_eq!(group(1.0, border + 8.0 - 1e-10), TouchGroup::D);
        }
    }

    #[test]
    fn standard_slides_pass_the_areas_majdataplay_judges() {
        // Where MajdataPlay accepts either of two areas (A2 or B2 for `1-3`, C or B8 and B7 or B6 for `1pp6`, A8
        // or B8 and A6 or B6 for `1V75`), the path runs along their border and one of them is returned.
        let cases: [(u8, SlideShape, u8, &[&str]); 10] = [
            (1, SlideShape::Straight, 3, &["A1", "A2", "A3"]),
            (1, SlideShape::Straight, 4, &["A1", "B2", "B3", "A4"]),
            (1, SlideShape::Straight, 6, &["A1", "B8", "B7", "A6"]),
            (1, SlideShape::Arc { clockwise: true }, 2, &["A1", "A2"]),
            (
                1,
                SlideShape::CenterLoop { clockwise: false },
                5,
                &["A1", "B8", "B7", "B6", "A5"],
            ),
            (
                1,
                SlideShape::WideLoop { clockwise: false },
                6,
                &["A1", "B1", "C", "B4", "A3", "A2", "B1", "C", "B7", "B6", "A6"],
            ),
            (
                1,
                SlideShape::WideLoop { clockwise: false },
                8,
                &["A1", "B1", "C", "B4", "A3", "A2", "A1", "A8"],
            ),
            (
                1,
                SlideShape::Zigzag { mirrored: false },
                5,
                &["A1", "B8", "B7", "C", "B3", "B4", "A5"],
            ),
            (1, SlideShape::Fan, 5, &["A1", "B1", "C", "B5", "A5"]),
            (2, SlideShape::Arc { clockwise: true }, 4, &["A2", "A3", "A4"]),
        ];
        for (start, shape, end, expected) in cases {
            assert_eq!(areas(start, shape.clone(), end), expected, "{start} {shape:?} {end}");
        }
        let grand_v: [(u8, &[&str]); 2] = [
            (2, &["A1", "A8", "A7", "B8", "B1", "A2"]),
            (5, &["A1", "A8", "A7", "A6", "A5"]),
        ];
        for (end, expected) in grand_v {
            let segments = [SlideSegment {
                shape: SlideShape::ViaKey,
                end: key(end),
                via: Some(key(7)),
            }];
            let visits: Vec<String> = judgment_areas(&slide_path(key(1), &segments))
                .iter()
                .map(|visit| visit.area.to_string())
                .collect();
            assert_eq!(visits, expected, "1V7{end}");
        }
    }

    #[test]
    fn judgment_areas_turn_with_the_slide() {
        let shapes = [
            SlideShape::Straight,
            SlideShape::CenterLoop { clockwise: true },
            SlideShape::WideLoop { clockwise: false },
            SlideShape::Zigzag { mirrored: true },
            SlideShape::ThroughCenter,
        ];
        for shape in shapes {
            for end in 2..=8 {
                let first = areas(1, shape.clone(), end);
                for start in 2..=8 {
                    let turned: Vec<String> = first
                        .iter()
                        .map(|name| {
                            let area: TouchArea = name.parse().unwrap();
                            match area.group() {
                                TouchGroup::C => area,
                                group => TouchArea::new(group, (area.index() - 1 + start - 1) % 8 + 1).unwrap(),
                            }
                            .to_string()
                        })
                        .collect();
                    let end = (end - 1 + start - 1) % 8 + 1;
                    assert_eq!(areas(start, shape.clone(), end), turned, "{start} {shape:?} {end}");
                }
            }
        }
    }

    #[test]
    fn touch_areas_tile_the_playfield() {
        assert_eq!(touch_area_at(Point::CENTER), TouchArea::CENTER);
        assert_eq!(touch_area_at(Point::polar(0.4, 22.5)).to_string(), "B1");
        assert_eq!(touch_area_at(Point::polar(0.9, 22.5)).to_string(), "A1");
        assert_eq!(touch_area_at(Point::polar(0.6, 0.0)).to_string(), "E1");
        assert_eq!(touch_area_at(Point::polar(0.95, 90.0)).to_string(), "D3");
        assert_eq!(touch_area_at(Point::polar(0.95, 359.9)).to_string(), "D1");
        assert_eq!(touch_area_at(Point::polar(0.7, 315.0)).to_string(), "E8");
        for group in [
            TouchGroup::A,
            TouchGroup::B,
            TouchGroup::C,
            TouchGroup::D,
            TouchGroup::E,
        ] {
            for index in 1..=8 {
                if let Ok(area) = TouchArea::new(group, index) {
                    assert_eq!(touch_area_at(touch_position(area)), area);
                }
            }
        }
    }

    fn shape_path(start: u8, shape: SlideShape, end: u8) -> Path {
        slide_path(
            key(start),
            &[SlideSegment {
                shape,
                end: key(end),
                via: None,
            }],
        )
    }

    /// The length of the two lines that touch the center circle from keys, plus `turn` radians around it.
    fn center_loop_length(turn: f64) -> f64 {
        let radius = code_circle(0).radius;
        2.0 * (1.0 - radius * radius).sqrt() + radius * turn
    }

    #[test]
    fn center_loops_go_round_the_center_circle_as_majdataplay_draws_them() {
        let path = shape_path(1, SlideShape::CenterLoop { clockwise: false }, 5);
        assert!(!path.approximate);
        assert!(
            (path.length() - center_loop_length(PI / 4.0)).abs() < 1e-3,
            "{}",
            path.length()
        );
        let circle = code_circle(0);
        assert!(path.points.iter().all(|&point| circle.outside(point) > -1e-6));
        // A loop that would end where it starts goes once around.
        let path = shape_path(1, SlideShape::CenterLoop { clockwise: false }, 6);
        assert!(
            (path.length() - center_loop_length(TAU)).abs() < 1e-3,
            "{}",
            path.length()
        );
        let path = shape_path(1, SlideShape::CenterLoop { clockwise: false }, 1);
        assert!(
            (path.length() - center_loop_length(1.25 * PI)).abs() < 1e-3,
            "{}",
            path.length()
        );
        assert_smooth(&path);
    }

    /// Mirrors a point left to right.
    fn mirrored(point: Point) -> Point {
        Point {
            x: -point.x,
            y: point.y,
        }
    }

    fn assert_mirrored(path: &Path, other: &Path) {
        assert_eq!(path.points.len(), other.points.len());
        for (a, b) in path.points.iter().zip(&other.points) {
            assert!(a.distance(mirrored(*b)) < 1e-9, "{a:?} {b:?}");
        }
    }

    #[test]
    fn clockwise_loops_and_zigzags_mirror_the_counterclockwise_ones() {
        for end in 1..=8 {
            let mirror = 9 - end;
            assert_mirrored(
                &shape_path(1, SlideShape::CenterLoop { clockwise: false }, end),
                &shape_path(8, SlideShape::CenterLoop { clockwise: true }, mirror),
            );
            assert_mirrored(
                &shape_path(1, SlideShape::WideLoop { clockwise: false }, end),
                &shape_path(8, SlideShape::WideLoop { clockwise: true }, mirror),
            );
        }
        assert_mirrored(
            &shape_path(1, SlideShape::Zigzag { mirrored: false }, 5),
            &shape_path(8, SlideShape::Zigzag { mirrored: true }, 4),
        );
    }

    #[test]
    fn wide_loops_go_round_a_side_circle_through_the_center() {
        // From key 1, `pp` goes counterclockwise around the side circle to the right of the center.
        let circle = code_circle(3);
        let path = shape_path(1, SlideShape::WideLoop { clockwise: false }, 3);
        assert!(!path.approximate);
        assert!(path.points.iter().all(|&point| circle.outside(point) > -1e-6));
        assert!(path.points.iter().any(|point| point.x > 0.9));
        assert_smooth(&path);
        // Toward the far keys a loop that would turn less than a quarter goes once more around.
        let circumference = TAU * circle.radius;
        let short = shape_path(1, SlideShape::WideLoop { clockwise: false }, 3).length();
        let far = shape_path(1, SlideShape::WideLoop { clockwise: false }, 5).length();
        assert!(far > short + circumference / 2.0, "{short} {far}");
        assert!(far < 2.0 + 1.2 * circumference, "{far}");
    }

    #[test]
    fn zigzags_turn_at_the_inner_nodes_beside_the_center() {
        let path = shape_path(1, SlideShape::Zigzag { mirrored: false }, 5);
        assert!(!path.approximate);
        let corners =
            [TouchArea::new(TouchGroup::B, 7), TouchArea::new(TouchGroup::B, 3)].map(|area| code_node(area.unwrap()));
        assert_eq!(path.points[1..3], corners);
        // The line between the corners passes through the center.
        assert!((path.points[1].x + path.points[2].x).abs() < 1e-9);
        assert!((path.points[1].y + path.points[2].y).abs() < 1e-9);
    }

    fn node(group: TouchGroup, index: u8) -> PathStep {
        PathStep::Node {
            area: TouchArea::new(group, index).unwrap(),
        }
    }

    fn turn(circle: u8, clockwise: bool) -> PathStep {
        PathStep::Turn { circle, clockwise }
    }

    fn code_path(start: u8, steps: Vec<PathStep>, end: u8) -> Path {
        slide_path(
            key(start),
            &[SlideSegment {
                shape: SlideShape::Code { steps },
                end: key(end),
                via: None,
            }],
        )
    }

    #[test]
    fn code_nodes_are_straight_lines() {
        let path = code_path(
            1,
            vec![
                node(TouchGroup::B, 3),
                PathStep::Node {
                    area: TouchArea::CENTER,
                },
            ],
            5,
        );
        assert!(!path.approximate);
        assert_eq!(path.points.len(), 4);
        assert!((path.points[1].distance(Point::CENTER) - (std::f64::consts::SQRT_2 - 1.0)).abs() < 1e-9);
        assert_eq!(path.points[2], Point::CENTER);
        // `A` nodes are the keys themselves, so a node on the start key adds nothing.
        let path = code_path(1, vec![node(TouchGroup::A, 1), node(TouchGroup::A, 3)], 5);
        assert_eq!(path.points.len(), 3);
    }

    #[test]
    fn turns_that_end_where_they_start_go_once_around() {
        // Around the judgment line back to the start key is a full circle, as in MajdataPlay.
        let path = code_path(1, vec![turn(9, true)], 1);
        assert!(!path.approximate);
        assert!((path.length() - TAU).abs() < 0.02, "{}", path.length());
        assert!(path.points.last().unwrap().distance(key_position(key(1))) < 1e-9);
        // Two turns on the same circle are a full circle, and so is reaching the start key after it.
        let path = code_path(1, vec![turn(9, true), turn(9, true)], 1);
        assert!((path.length() - 2.0 * TAU).abs() < 0.04, "{}", path.length());
    }

    #[test]
    fn turns_between_the_judgment_line_and_a_side_circle_follow_a_circle_touching_both() {
        // From key 3 clockwise round the judgment line, onto side circle 2 and back out to the judgment line.
        let path = code_path(3, vec![turn(9, true), turn(2, true), turn(9, true)], 8);
        assert!(!path.approximate);
        assert_smooth(&path);
        assert!(
            path.points
                .iter()
                .all(|point| point.distance(Point::CENTER) < 1.0 + 1e-9)
        );
        assert!(path.points.last().unwrap().distance(key_position(key(8))) < 1e-9);
        // The joining circle touches the side circle and the judgment line from inside.
        let side = code_circle(2);
        for clockwise in [true, false] {
            let (joining, side_angle, edge_angle) = transfer_circle(side, clockwise);
            assert!(joining.at(side_angle).distance(side.at(side_angle)) < 1e-9);
            assert!((joining.at(edge_angle).distance(Point::CENTER) - 1.0).abs() < 1e-9);
            assert!((joining.center.distance(side.center) - (joining.radius - side.radius)).abs() < 1e-9);
        }
    }

    /// Checks that every corner of a path turns by a small angle, so there is no kink where it meets a circle.
    fn assert_smooth(path: &Path) {
        for corner in path.points.windows(3) {
            let (a, b) = (minus(corner[1], corner[0]), minus(corner[2], corner[1]));
            let turn = (a.x * b.y - a.y * b.x).atan2(dot(a, b));
            assert!(turn.abs() < 0.2, "{turn} at {:?}", corner[1]);
        }
    }

    #[test]
    fn turns_join_and_leave_their_circle_smoothly() {
        // Around the small center circle from key 1 to key 5: the path never enters the circle.
        let path = code_path(1, vec![turn(0, false)], 5);
        let circle = code_circle(0);
        assert!(path.points.iter().all(|&point| circle.outside(point) > -1e-6));
        assert!(path.points.last().unwrap().distance(key_position(key(5))) < 1e-9);
        assert_smooth(&path);
        // From one side circle to the next along the line that touches both.
        let path = code_path(1, vec![turn(2, true), turn(4, true)], 6);
        assert_smooth(&path);
        assert!(path.points.last().unwrap().distance(key_position(key(6))) < 1e-9);
    }

    #[test]
    fn finds_paths_that_cannot_be_drawn() {
        assert_eq!(
            code_problem(key(1), &[node(TouchGroup::A, 3), turn(5, false)], key(7)),
            None
        );
        let inside = code_problem(key(1), &[node(TouchGroup::B, 1), turn(1, false)], key(5));
        assert!(inside.unwrap().contains("inside circle 1"));
        let reverse = code_problem(key(1), &[turn(0, false), turn(0, true)], key(5));
        assert!(reverse.unwrap().contains("direction"));
        let jump = code_problem(key(1), &[turn(9, true), turn(0, true)], key(5));
        assert!(jump.unwrap().contains("circles 0 and 9"));
        let missing = code_problem(key(1), &[node(TouchGroup::D, 1)], key(5));
        assert!(missing.unwrap().contains("D1"));
        assert!(code_problem(key(1), &[turn(10, true)], key(5)).is_some());
        let still = code_problem(key(1), &[node(TouchGroup::A, 1)], key(1));
        assert!(still.unwrap().contains("never leaves"));
        assert_eq!(code_problem(key(1), &[turn(0, true)], key(1)), None, "a turn moves");
    }
}
