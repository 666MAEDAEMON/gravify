//! Keeps peaks below a ceiling without cutting them off.

use std::collections::VecDeque;

/// Holds back the peaks. It sees them ahead of time, so nothing is cut off.
pub struct Limiter {
    delay: VecDeque<[f32; 2]>,
    ahead: usize,
    /// The lowest gains that are still to come, with their frames.
    lows: VecDeque<(u64, f32)>,
    frame: u64,
    held: f32,
    release: f32,
    window: VecDeque<f32>,
    /// Of `1 - gain` over the window.
    sum: f64,
    /// Frames since the gain was last below one.
    clear: usize,
}

impl Limiter {
    /// `attack` is how far ahead it sees, `release` how long it takes to let go, both in seconds.
    pub fn new(rate: f64, attack: f64, release: f64) -> Self {
        let ahead = ((attack * rate) as usize).max(1);
        Self {
            delay: VecDeque::with_capacity(ahead + 1),
            ahead,
            lows: VecDeque::with_capacity(ahead + 2),
            frame: 0,
            held: 1.0,
            release: 1.0 - (-1.0 / (release * rate)).exp() as f32,
            window: std::iter::repeat_n(1.0, ahead).collect(),
            sum: 0.0,
            clear: ahead,
        }
    }

    /// So many frames it keeps.
    pub fn delay(&self) -> usize {
        self.ahead
    }

    /// Takes a frame and gives the one that came [`Self::delay`] before it.
    pub fn run(&mut self, frame: [f32; 2], ceiling: f32) -> Option<[f32; 2]> {
        let peak = frame[0].abs().max(frame[1].abs());
        let need = if peak > ceiling { ceiling / peak } else { 1.0 };
        while self.lows.back().is_some_and(|l| l.1 >= need) {
            self.lows.pop_back();
        }
        self.lows.push_back((self.frame, need));
        if self.lows.front().is_some_and(|l| l.0 + (self.ahead as u64) < self.frame) {
            self.lows.pop_front();
        }
        self.frame += 1;
        let low = self.lows.front().map_or(1.0, |l| l.1);
        let up = self.held + (1.0 - self.held) * self.release;
        self.held = low.min(if up > 0.99999 { 1.0 } else { up });
        self.window.push_back(self.held);
        let gone = self.window.pop_front().unwrap_or(1.0);
        self.sum += f64::from(1.0 - self.held) - f64::from(1.0 - gone);
        self.clear = if self.held < 1.0 { 0 } else { self.clear + 1 };
        self.delay.push_back(frame);
        if self.delay.len() <= self.ahead {
            return None;
        }
        let frame = self.delay.pop_front()?;
        if self.clear > self.ahead {
            // Not a bit is changed when there is nothing to do.
            self.sum = 0.0;
            return Some(frame);
        }
        let gain = (1.0 - self.sum / self.ahead as f64) as f32;
        // The last bit may be rounded up past full scale. What is louder than that was so before the limiter let go.
        let round = |s: f32| if (1.0..1.000_001).contains(&s.abs()) { s.signum() } else { s };
        Some(frame.map(|s| round(s * gain)))
    }
}
