//! Map the actual preview layout to independently replaceable play-skin assets.

use std::collections::HashMap;

use urg_library::local::{GradePosition, PerfectLabel};
use urg_resources::mix::{Part, Scope, Slot, Variant};
use urg_urc::line::LineNoteKind;
use urg_urc::ring::{NoteModifiers, RingNoteKind, SlideHead, TapStyle};
use urg_urc::{Chart, ObjectId};

use crate::grades::{Award, Family, GradeStyle, Landing, Mark};
use crate::{Scene, TouchPiece, View};

mod atlas;
mod library;
mod lines;
mod sounds;
/// Longest accepted hit animation before applying the player's duration multiplier.
pub(crate) const MAX_IMPACT_SECONDS: f64 = 10.0;

pub use atlas::{AtlasError, Impact, LayerUsage, Skin, Sprite, Stretch};
pub use library::{Assignment, Book, Catalog, Context, Edit, EditError, ImportError, Installed, Profile, Selection};
pub use lines::{LineSource, LineTextures, LineUsage};
pub use sounds::{HitSample, HitSounds, SKIN_SOUNDS};

pub use urg_resources::mix::Counts;

// Only ring Touch overlaps depend on the preview controls. Recompute lazily when
// inspecting the mixer, never for every frame or every input while moving a slider.
#[derive(Default)]
pub(crate) struct TouchCounts {
    preview: urg_renderer::Preview,
    cached: std::sync::OnceLock<Counts>,
}

impl TouchCounts {
    pub fn update(&mut self, preview: urg_renderer::Preview) {
        let previous = self.preview;
        self.preview = preview;
        if preview.is_auto != previous.is_auto
            || preview.touch_speed != previous.touch_speed
            || (preview.touch_speed.is_none() && preview.scroll_rate != previous.scroll_rate)
        {
            self.cached.take();
        }
    }
}

/// Compress the chart once. Label choices and filters can then change without another scan.
pub(crate) struct GradeCounts {
    ring: Vec<(Mark, usize)>,
    lines: usize,
}

impl GradeCounts {
    fn prepare(view: &View) -> Self {
        let mut ring = Vec::<(Mark, usize)>::new();
        for &mark in view.ring_marks().between(f64::NEG_INFINITY, f64::MAX) {
            // These are the only event properties that affect the label or its visibility.
            let key = |m: Mark| (m.family, m.is_press, matches!(m.landing, Landing::Key(_)));
            if let Some((_, count)) = ring.iter_mut().find(|(first, _)| key(*first) == key(mark)) {
                *count += 1;
            } else {
                ring.push((mark, 1));
            }
        }
        let lines = view
            .demo()
            .hits()
            .iter()
            .filter(|hit| matches!(hit.target, urg_gameplay::demo::Target::Line { .. }))
            .count();
        Self { ring, lines }
    }
}

impl View {
    /// One possible impact per target. Repeated Hold bursts do not dependably map to
    /// objects because their emission rate can depend on display updates.
    pub(crate) fn count_impacts(&mut self) {
        self.skin_counts
            .record(&[Slot::normal(Part::HitEffect)], self.demo().hits().len());
    }

    /// Counts for the current grade configuration, before simultaneous labels coalesce
    /// at the same position. Each grade includes the base and optional shine only once.
    pub fn play_skin_counts(&self, style: GradeStyle) -> Counts {
        let multi = style.feedback.highlights_multi();
        let feedback = style.feedback;
        let tracks = feedback.shows_track() && feedback.slide_size != Some(0);
        let taps = feedback.tap_size != Some(0);
        let holds = feedback.hold_size != Some(0);
        let touches = feedback.touch_size != Some(0);
        let colorable =
            if self.touch_counts.preview.is_auto && style.line_indicator == urg_library::local::LineIndicator::ApFc {
                self.line_textures().colorable
            } else {
                0
            };
        let mut result = if multi && tracks && taps && holds && touches && colorable == 0 {
            self.skin_counts().clone()
        } else {
            // Reclassify only the appearances. Preserve protected layers, shared stars,
            // high-value notes, sounds and all saved per-variant assignments.
            let mut singles = Counts::default();
            let mut plain = Vec::new();
            for (group, count) in self.skin_counts().groups() {
                if colorable > 0 && group == [LineTextures::SLOT] {
                    // The same line uses the texture and palette slots. A replacement at
                    // the judgment-area level must count it only once.
                    singles.record(&[LineTextures::SLOT, Skin::LINE_COLORS[0]], colorable);
                    if count > colorable {
                        singles.record(group, count - colorable);
                    }
                    continue;
                }
                // RingArt and TouchArt record the base first. Count one head even when its
                // moving guide uses the same skin, and keep original-line gestures independent.
                let visible = match group[0].part {
                    Part::Tap | Part::Slide => taps,
                    Part::Drag => taps || self.gestures.choices.drags != urg_converter::GesturePlacement::Key,
                    Part::Flick => taps || self.gestures.choices.flicks != urg_converter::GesturePlacement::Key,
                    Part::Hold => holds,
                    Part::Touch => touches,
                    Part::SlidePath => tracks,
                    _ => true,
                };
                if !visible {
                    continue;
                }
                if multi {
                    singles.record(group, count);
                    continue;
                }
                plain.clear();
                plain.extend(group.iter().map(|&slot| {
                    let variant = match slot.variant {
                        Variant::Simultaneous => Variant::Normal,
                        Variant::DoubleEach => Variant::Double,
                        Variant::ActiveEach => Variant::Active,
                        other => other,
                    };
                    Slot { variant, ..slot }
                }));
                singles.record(&plain, count);
            }
            singles
        };
        let ring = self.is_ring();
        let position = style.placement(ring);
        if position == GradePosition::Hidden || style.feedback.grade_opacity == Some(0) {
            return result;
        }
        let counts = self.grade_counts.get_or_init(|| GradeCounts::prepare(self));
        let mut record = |award: Award, count| {
            if let Some((base, overlay)) = award.art() {
                if let Some(overlay) = overlay {
                    result.record(&[base, overlay], count);
                } else {
                    result.record(&[base], count);
                }
            }
        };
        let visible = |distance| position == GradePosition::Combo || distance != 0;
        for &(mark, count) in &counts.ring {
            let distance = match mark.landing {
                Landing::Key(_) => style.outer_distance,
                Landing::Touch(_) => style.inner_distance,
            };
            if visible(distance) && style.accepts(&mark) {
                record(style.award(mark), count);
            }
        }
        if ring {
            // Retained Flicks and Drags on the original lines follow the ring's key settings.
            if visible(style.outer_distance)
                && style.shows_ring(Family::Key, urg_gameplay::ring::Grade::CriticalPerfect)
            {
                record(
                    Award::plain(style.perfect_label == PerfectLabel::Critical),
                    counts.lines,
                );
            }
        } else if style.shows_line(urg_gameplay::falling::Grade::Perfect) {
            record(Award::plain(false), counts.lines);
        }
        result
    }

    // Count sound slots before host decoding and same-onset voice merging. A temporarily masked
    // choice still belongs to the preset and must be included in a replacement prompt.
    pub(crate) fn count_sound_slots(&mut self) {
        let mut totals = SKIN_SOUNDS.map(|(role, part)| (role, part, 0));
        for cue in self.unsorted_cues() {
            if let Some((_, _, count)) = totals.iter_mut().find(|(role, _, _)| *role == cue.sound) {
                *count += 1;
            }
        }
        for (_, part, count) in totals {
            if count != 0 {
                self.skin_counts.record(&[Slot::normal(part)], count);
            }
        }
    }

    /// The exact variant counts for conflict prompts, including assets masked by the current priority.
    pub fn skin_counts(&self) -> &Counts {
        let Scene::Ring { scene, .. } = self.scene() else {
            return &self.skin_counts;
        };
        let preview = self.touch_counts.preview;
        self.touch_counts.cached.get_or_init(|| {
            let mut counts = self.skin_counts.clone();
            for touch in scene.touch_appearances(preview) {
                if self.gestures.entries.contains_key(&touch.id) {
                    continue;
                }
                let art = RingArt::new(Part::Touch, touch.modifiers, touch.is_each, false);
                let arrival = !preview.is_auto && !touch.is_hold;
                TouchArt::new(art.base, touch.is_hold).record(&mut counts, touch.behind, arrival);
            }
            counts
        })
    }

    /// Count the occurrences targeted by an edit without mutating or playing the chart.
    pub fn skin_uses(&self, scope: Scope) -> usize {
        self.skin_counts().uses(scope)
    }
}

impl crate::grades::Award {
    /// The base image and optional highlight. Numeric labels never borrow an unrelated word.
    pub(crate) fn art(self) -> Option<(Slot, Option<Slot>)> {
        let (part, variant, overlay) = match self {
            Self::Points(points) => {
                let &(_, part) = Part::BREAK_SCORES.iter().find(|&&(value, _)| value == points)?;
                (
                    part,
                    Variant::Normal,
                    (part == Part::Break2600).then_some(Variant::Shine),
                )
            }
            Self::Word { critical, shine } => {
                let (base, highlight) = if critical {
                    (Variant::CriticalPerfect, Variant::CriticalPerfectShine)
                } else {
                    (Variant::Perfect, Variant::PerfectShine)
                };
                (Part::JudgementText, base, shine.then_some(highlight))
            }
        };
        Some((Slot { part, variant }, overlay.map(|variant| Slot { part, variant })))
    }
}

pub(crate) fn line_slot(kind: LineNoteKind, each: bool) -> Slot {
    let part = match kind {
        LineNoteKind::Tap => Part::Tap,
        LineNoteKind::Hold => Part::Hold,
        LineNoteKind::Drag => Part::Drag,
        LineNoteKind::Flick => Part::Flick,
    };
    Slot::note(part, each)
}

pub(crate) struct RingArt {
    pub base: Slot,
    pub ex: Option<Slot>,
}

impl RingArt {
    pub fn new(part: Part, modifiers: NoteModifiers, each: bool, double: bool) -> Self {
        use Variant::*;
        let variant = match (double, modifiers.is_mine, modifiers.is_break, each) {
            (true, true, true, _) => DoubleBreakMine,
            (true, true, false, _) => DoubleMine,
            (true, false, true, _) => DoubleBreak,
            (true, false, false, true) => DoubleEach,
            (true, false, false, false) => Double,
            (false, true, true, _) => BreakMine,
            (false, true, false, _) => Mine,
            (false, false, true, _) => Break,
            (false, false, false, true) => Simultaneous,
            (false, false, false, false) => Normal,
        };
        let base = Slot { part, variant };
        let ex = (modifiers.is_ex && matches!(part, Part::Tap | Part::Hold | Part::Slide)).then_some(Slot {
            part,
            variant: match (double, modifiers.is_break) {
                (true, true) => DoubleBreakEx,
                (true, false) => DoubleEx,
                (false, true) => BreakEx,
                (false, false) => Ex,
            },
        });
        Self { base, ex }
    }

    fn record(self, counts: &mut Counts) {
        // Auto play never presses a mine or releases a Hold early.
        let active = self
            .base
            .held()
            .filter(|_| !matches!(self.base.variant, Variant::Mine | Variant::BreakMine));
        match (self.ex, active) {
            (Some(layer), Some(active)) => counts.record(&[self.base, layer, active], 1),
            (None, Some(active)) => counts.record(&[self.base, active], 1),
            (Some(layer), None) => counts.record(&[self.base, layer], 1),
            (None, None) => counts.record(&[self.base], 1),
        }
    }
}

/// One Touch can contribute to several mixer choices but counts as one note in conflicts.
pub(crate) struct TouchArt {
    pub base: Slot,
    pub point: Slot,
    pub hold: Option<([Slot; 4], Slot)>,
}

impl TouchArt {
    pub fn new(base: Slot, is_hold: bool) -> Self {
        let point = Slot {
            part: Part::TouchPoint,
            ..base
        };
        // An EACH Touch Hold uses its EACH center, but has the same four colored corners as a single.
        let variant = match base.variant {
            Variant::Simultaneous => Variant::Normal,
            other => other,
        };
        let hold = is_hold.then(|| {
            let corners = Part::TOUCH_HOLD_CORNERS.map(|part| Slot { part, variant });
            let border = Slot {
                part: Part::TouchHoldBorder,
                variant,
            };
            (corners, border)
        });
        Self { base, point, hold }
    }

    pub fn from_piece(piece: &TouchPiece) -> Self {
        let flags = NoteModifiers {
            is_ex: piece.is_ex,
            is_break: piece.is_break,
            is_mine: piece.is_mine,
        };
        let art = RingArt::new(Part::Touch, flags, piece.is_each, false);
        Self::new(art.base, piece.end > piece.start)
    }

    fn record(self, counts: &mut Counts, behind: [bool; 2], arrival: bool) {
        let mut slots = [self.base; 10];
        slots[1] = self.point;
        let mut used = 2;
        if let Some((corners, border)) = self.hold {
            slots[2..6].copy_from_slice(&corners);
            slots[6] = border;
            used = 7;
        }
        for (part, shown) in Part::TOUCH_LAYERS.into_iter().zip(behind) {
            if shown {
                slots[used] = Slot { part, ..self.base };
                used += 1;
            }
        }
        if arrival {
            slots[used] = Slot::normal(Part::TouchArrival);
            used += 1;
        }
        counts.record(&slots[..used], 1);
    }
}

pub(crate) fn counts(
    chart: &Chart,
    scene: &Scene,
    mapped: Option<&HashMap<ObjectId, bool>>,
    touches: &HashMap<ObjectId, TouchPiece>,
    gestures: &crate::gestures::Gestures,
) -> Counts {
    let mut counts = Counts::default();
    match scene {
        Scene::Lines(scene) => {
            for (note, each) in scene.note_appearances() {
                let each = mapped.map_or(each, |flags| flags.get(&note.id).copied().unwrap_or(false));
                if let Some(piece) = touches.get(&note.id) {
                    // Four converging pieces are one Touch in the player's count.
                    if piece.is_judged {
                        TouchArt::from_piece(piece).record(&mut counts, [false; 2], false);
                    }
                } else {
                    counts.record(&[line_slot(note.kind, each)], 1);
                }
            }
        }
        Scene::Ring { scene, .. } => {
            for action in gestures.entries.values() {
                counts.record(
                    &[line_slot(action.kind, gestures.simultaneous.contains(&action.target))],
                    1,
                );
            }
            let eaches = scene.eaches();
            for (modifiers, each, fan) in scene.track_appearances() {
                let art = RingArt::new(Part::SlidePath, modifiers, each, false);
                if fan {
                    // All eleven bands and the ordinary arrow fallback refer to one track.
                    let mut slots = [art.base; Part::FAN_BANDS.len() + 1];
                    for (slot, part) in slots[1..].iter_mut().zip(Part::FAN_BANDS) {
                        slot.part = part;
                    }
                    counts.record(&slots, 1);
                } else {
                    art.record(&mut counts);
                }
            }
            for note in chart.ring.iter().flat_map(|ring| &ring.notes) {
                if gestures.entries.contains_key(&note.id) {
                    continue;
                }
                let each = eaches.contains(&note.id);
                let part = match &note.kind {
                    RingNoteKind::Tap {
                        style: TapStyle::Ring, ..
                    } => Part::Tap,
                    RingNoteKind::Tap { .. } => Part::Slide,
                    RingNoteKind::Hold { .. } => Part::Hold,
                    // Added by View::skin_counts at the active Touch speed.
                    RingNoteKind::Touch { .. } | RingNoteKind::TouchHold { .. } => continue,
                    RingNoteKind::Slide { head, .. } => match head {
                        SlideHead::Tap => Part::Tap,
                        SlideHead::Star => Part::Slide,
                        SlideHead::Hidden { .. } => continue,
                    },
                    RingNoteKind::Raw { .. } => continue,
                };
                RingArt::new(part, note.modifiers, each, scene.is_double_star(note.id)).record(&mut counts);
            }
        }
    }
    counts
}
