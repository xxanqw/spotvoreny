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
    Lyrics,
}

#[derive(Default)]
pub struct Motion {
    pub y: f32,
    target: f32,
    limit: f32,
    last: Option<Instant>,
}

impl Motion {
    pub fn reset(&mut self) {
        *self = Self::default()
    }
    pub fn constrain(&mut self, extent: f32, viewport: f32) {
        self.limit = (extent - viewport).max(0.);
        self.y = self.y.min(self.limit);
        self.target = self.target.min(self.limit);
    }
    pub fn wheel(&mut self, delta: ScrollDelta) {
        let distance = f32::from(delta.pixel_delta(px(36.)).y);
        if distance == 0. {
            return;
        }
        if delta.precise() {
            // Wayland touchpads already deliver high resolution, inertial pixel deltas.
            self.y = (self.y - distance).clamp(0., self.limit);
            self.target = self.y;
            self.last = None;
        } else {
            if (self.target - self.y) * distance > 0. {
                self.target = self.y
            }
            self.target = (self.target - distance).clamp(0., self.limit);
            self.last.get_or_insert_with(Instant::now);
        }
    }
    pub fn step(&mut self, now: Instant) -> bool {
        let Some(last) = self.last else { return false };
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
    pub fn jump_fraction(&mut self, ratio: f32) {
        self.jump(ratio * self.limit)
    }
    pub fn jump(&mut self, y: f32) {
        self.y = y.clamp(0., self.limit);
        self.target = self.y;
        self.last = None;
    }
    pub fn thumb(&self, h: f32) -> Option<(f32, f32)> {
        if self.limit <= 0. {
            return None;
        }
        let len = (h * h / (h + self.limit)).max(28.).min(h);
        Some(((h - len) * self.y / self.limit, len))
    }
}

/// `start` is the row block's top within the clipped viewport. Only overscan
/// two rows on each side so large jumps never materialize intervening rows.
pub fn visible(start: f32, h: f32, stride: f32, len: usize) -> Range<usize> {
    let lo = ((-start / stride).floor() as usize)
        .saturating_sub(2)
        .min(len);
    let hi = (((h - start) / stride).ceil() as usize)
        .saturating_add(2)
        .min(len);
    lo..hi
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;
    #[test]
    fn bounds_and_overscan() {
        assert_eq!(visible(350., 700., 50., 100_000), 0..9);
        assert_eq!(visible(-250000., 700., 50., 100_000), 4998..5016);
        assert_eq!(visible(-4999950., 700., 50., 100_000), 99997..100000);
        assert!(visible(-180., 600., 50., 0).is_empty());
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
