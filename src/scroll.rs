//! Frame-paced scrolling and bounded row windows for fixed-height virtual lists.
use gpui::{ScrollDelta, px};
use std::ops::Range;
use std::time::Instant;

#[derive(Clone, Copy)]
#[repr(usize)]
pub enum Pane {
    Main,
    Library,
    Queue,
    Menu,
    Now,
    Previous,
}

// The row and its input handlers share a position, independent of the page's vertical scroll.
pub type Strip = std::rc::Rc<std::cell::RefCell<Motion>>;

#[derive(Default)]
pub struct Motion {
    pub y: f32,
    target: f32,
    limit: f32,
    last: Option<Instant>,
    shown: Option<Instant>,
    hovered: bool,
    pub dragging: bool,
    slide: f32,
    slide_time: Option<Instant>,
}

impl Motion {
    pub fn restore(&mut self, y: f32) {
        self.limit = y;
        self.jump(y)
    }
    pub fn reset(&mut self) {
        *self = Self::default()
    }
    pub fn constrain(&mut self, extent: f32, viewport: f32) {
        self.limit = (extent - viewport).max(0.);
        if self.limit == 0. {
            self.hovered = false;
        }
        self.y = self.y.min(self.limit);
        self.target = self.target.min(self.limit);
    }
    pub fn wheel(&mut self, delta: ScrollDelta) {
        self.scroll_by(f32::from(delta.pixel_delta(px(36.)).y), delta.precise())
    }
    pub fn horizontal_wheel(&mut self, delta: ScrollDelta) {
        let d = delta.pixel_delta(px(52.));
        let distance = if d.x.abs() > d.y.abs() { d.x } else { d.y };
        self.scroll_by(f32::from(distance), delta.precise())
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    pub fn slide_to(&mut self, target: f32) {
        self.target = target.clamp(0., self.limit);
        self.last.get_or_insert_with(Instant::now);
    }
    fn scroll_by(&mut self, distance: f32, precise: bool) {
        if distance == 0. {
            return;
        }
        self.show();
        if precise {
            // Wayland touchpads already deliver high resolution, inertial pixel deltas.
            self.y = (self.y - distance).clamp(0., self.limit);
            self.target = self.y;
            self.last = None;
        } else {
            if (self.target - self.y) * distance > 0. {
                self.target = self.y
            }
            self.slide_to(self.target - distance);
        }
    }
    pub fn step(&mut self, now: Instant) -> bool {
        let Some(last) = self.last else { return false };
        self.shown = Some(now);
        let dt = now.saturating_duration_since(last).as_secs_f32();
        // Exponential ease-out has the same response on 60 and 144 Hz displays.
        self.y += (self.target - self.y) * (1. - (-24. * dt).exp());
        if (self.target - self.y).abs() < 0.35 {
            self.y = self.target;
            self.last = None;
            false
        } else {
            self.last = Some(now);
            true
        }
    }
    pub fn finish(&mut self) {
        self.jump(self.target)
    }
    pub fn jump_fraction(&mut self, ratio: f32) {
        self.jump(ratio * self.limit)
    }
    pub fn jump(&mut self, y: f32) {
        self.y = y.clamp(0., self.limit);
        self.target = self.y;
        self.last = None;
    }
    pub fn show(&mut self) {
        self.shown = Some(Instant::now());
    }
    pub fn hover(&mut self, on: bool) {
        self.hovered = on;
        self.show();
    }
    pub fn highlighted(&self) -> bool {
        self.hovered || self.dragging
    }
    pub fn reveal(&self) -> f32 {
        // Smooth both ends of a reversible slide, including a new wheel event mid-hide.
        self.slide * self.slide * (3. - 2. * self.slide)
    }
    pub fn animate_thumb(&mut self, now: Instant, dragging: bool) -> bool {
        self.dragging = dragging;
        let open = self.shown.is_some() || self.highlighted();
        let target = if open { 1. } else { 0. };
        if self.slide == target {
            self.slide_time = None;
            return false;
        }
        let last = self.slide_time.replace(now).unwrap_or(now);
        let dt = now.saturating_duration_since(last).as_secs_f32();
        self.slide = (self.slide + if open { dt / 0.145 } else { -dt / 0.210 }).clamp(0., 1.);
        if self.slide == target {
            self.slide_time = None;
        }
        self.slide != target
    }
    pub fn hide_idle(&mut self, now: Instant) -> bool {
        if self.highlighted() {
            return false;
        }
        if self.shown.is_some_and(|t| {
            now.saturating_duration_since(t) >= std::time::Duration::from_millis(700)
        }) {
            self.shown = None;
            true
        } else {
            false
        }
    }
    pub fn thumb(&self, h: f32) -> Option<(f32, f32)> {
        if self.slide == 0. {
            return None;
        }
        if self.limit <= 0. {
            return None;
        }
        let len = (h * h / (h + self.limit)).max(28.).min(h);
        Some(((h - len) * self.y / self.limit, len))
    }
}

/// Wayland sends pixel deltas without a start or end phase. Group a burst
/// including its inertial tail so one swipe travels at most one page.
#[derive(Default)]
pub struct Swipe {
    last: Option<Instant>,
    x: f32,
    vertical: f32,
    done: bool,
}
impl Swipe {
    pub fn update(&mut self, e: &gpui::ScrollWheelEvent, now: Instant) -> Option<bool> {
        use gpui::TouchPhase;
        if !matches!(e.touch_phase, TouchPhase::Moved)
            || self
                .last
                .is_none_or(|t| now.saturating_duration_since(t).as_millis() > 200)
        {
            *self = Self::default();
        }
        let ScrollDelta::Pixels(delta) = e.delta else {
            return None;
        };
        if matches!(e.touch_phase, TouchPhase::Ended) || e.modifiers != gpui::Modifiers::default() {
            return None;
        }
        self.last = Some(now);
        if self.done {
            return None;
        }
        self.x += f32::from(delta.x);
        self.vertical += f32::from(delta.y).abs();
        if self.vertical > 16. && self.vertical * 2. >= self.x.abs() {
            self.done = true;
        } else if self.x.abs() >= 105. {
            self.done = true;
            return Some(self.x < 0.);
        }
        None
    }
}

/// Only rows intersecting the viewport need layout, hit testing and paint.
/// `start` is the row block's top within the clipped viewport.
pub fn visible(start: f32, h: f32, stride: f32, len: usize) -> Range<usize> {
    let lo = ((-start / stride).floor() as usize).min(len);
    let hi = (((h - start) / stride).ceil() as usize).min(len);
    lo..hi
}

/// Warm adjacent covers without building off-screen rows or traversing a jump.
pub fn adjacent(rows: Range<usize>, len: usize) -> impl Iterator<Item = usize> {
    let margin = if rows.is_empty() { 0 } else { 2 };
    let start = rows.start.saturating_sub(margin);
    let end = rows.end.saturating_add(margin).min(len);
    (start..rows.start).chain(rows.end..end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;
    #[test]
    fn overlay_thumb_is_transient_and_does_not_change_position() {
        let mut m = Motion::default();
        m.constrain(1200., 300.);
        assert!(m.thumb(300.).is_none());
        m.wheel(ScrollDelta::Pixels(point(px(0.), px(-60.))));
        let t = m.shown.unwrap();
        use std::time::Duration;
        assert!(m.animate_thumb(t, false));
        assert!(m.animate_thumb(t + Duration::from_millis(70), false));
        assert!(m.reveal() > 0. && m.reveal() < 1.);
        assert!(!m.animate_thumb(t + Duration::from_millis(200), false));
        assert_eq!(m.thumb(300.), Some((15., 75.)));
        assert!(!m.hide_idle(t + std::time::Duration::from_millis(650)));
        m.hover(true);
        assert!(!m.hide_idle(t + Duration::from_secs(2)));
        m.hover(false);
        m.animate_thumb(t + Duration::from_secs(2), true);
        assert!(!m.hide_idle(t + Duration::from_secs(3)));
        m.animate_thumb(t + Duration::from_secs(3), false);
        assert!(m.hide_idle(t + Duration::from_secs(3)));
        assert!(m.animate_thumb(t + Duration::from_secs(3), false));
        assert!(m.animate_thumb(t + Duration::from_millis(3100), false));
        assert!(m.reveal() > 0. && m.reveal() < 1.);
        assert!(!m.animate_thumb(t + Duration::from_secs(4), false));
        assert!(m.thumb(300.).is_none());
        assert_eq!(m.y, 60.);
    }
    #[test]
    fn swipes_travel_once_and_ignore_vertical_motion() {
        let mut swipe = Swipe::default();
        let delta = |x, y| gpui::ScrollWheelEvent {
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            ..Default::default()
        };
        let t = Instant::now();
        assert_eq!(swipe.update(&delta(75., 1.), t), None);
        assert_eq!(swipe.update(&delta(55., 2.), t), Some(false));
        assert_eq!(swipe.update(&delta(180., 2.), t), None);
        let t = t + std::time::Duration::from_secs(1);
        assert_eq!(swipe.update(&delta(12., 60.), t), None);
        assert_eq!(swipe.update(&delta(-125., 2.), t), None);
        assert_eq!(
            swipe.update(&delta(-150., 1.), t + std::time::Duration::from_secs(1)),
            Some(true)
        );
    }

    #[test]
    fn viewport_and_cover_prefetch_are_bounded() {
        assert_eq!(visible(350., 700., 50., 100_000), 0..7);
        assert_eq!(visible(-250000., 700., 50., 100_000), 5000..5014);
        assert_eq!(visible(-250000.5, 700., 50., 100_000), 5000..5015);
        assert_eq!(visible(-4999950., 700., 50., 100_000), 99999..100000);
        assert!(visible(-180., 600., 50., 0).is_empty());
        assert_eq!(
            adjacent(5000..5014, 100000).collect::<Vec<_>>(),
            [4998, 4999, 5014, 5015]
        );
        assert_eq!(adjacent(0..8, 9).collect::<Vec<_>>(), [8]);
        assert_eq!(adjacent(9..10, 10).collect::<Vec<_>>(), [7, 8]);
        assert_eq!(adjacent(0..0, 100).count(), 0);
    }
    #[test]
    fn wheel_reverses_and_pixels_do_not_double_ease() {
        let mut m = Motion::default();
        m.constrain(1000., 200.);
        m.wheel(ScrollDelta::Lines(point(0., -3.)));
        let t = m.last.unwrap();
        assert!(m.step(t + std::time::Duration::from_millis(16)));
        assert!(m.y > 0. && m.y < 108.);
        let y = m.y;
        m.wheel(ScrollDelta::Lines(point(0., 1.)));
        assert!(m.target < y);
        m.wheel(ScrollDelta::Pixels(point(px(0.), px(-9.5))));
        assert_eq!(m.y, y + 9.5);
        assert!(!m.step(Instant::now()));
        m.constrain(150., 200.);
        assert_eq!(m.y, 0.);
    }
}
