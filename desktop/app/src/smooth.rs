//! Evens out pointer movement from the watch. Moves reach the PC once per radio connection
//! interval (about 60 ms in the owner's logs, often two at once, sometimes a whole interval
//! late), so carried out as they come the pointer jumps 10–20 times a second. Instead, each
//! move is spread over the time until the next one is expected, in small steps, at the cost
//! of about one interval of delay.

use std::time::{Duration, Instant};

/// Moves closer together than this came in the same radio exchange.
const SAME_EXCHANGE: Duration = Duration::from_millis(10);
/// Gaps longer than this are pauses or missed exchanges, not the rhythm of the link.
const LONGEST_RHYTHM: Duration = Duration::from_millis(150);
const MIN_INTERVAL: Duration = Duration::from_millis(10);
const MAX_INTERVAL: Duration = Duration::from_millis(100);
const FIRST_INTERVAL: Duration = Duration::from_millis(40);
/// Spread a little longer than the gap, so that a move arriving slightly late finds the
/// pointer still moving rather than stopped. The rest carries over into the next move.
const SPREAD: f64 = 1.2;

pub struct Smoother {
    pending: (f64, f64),
    /// The pending movement is to be carried out by then.
    deadline: Instant,
    last_step: Instant,
    last_arrival: Option<Instant>,
    /// The gap between radio exchanges, learnt from the moves.
    interval: Duration,
}

impl Smoother {
    pub fn new(now: Instant) -> Self {
        Self { pending: (0.0, 0.0), deadline: now, last_step: now, last_arrival: None, interval: FIRST_INTERVAL }
    }

    /// A move from the watch, in pixels.
    pub fn push(&mut self, now: Instant, dx: f64, dy: f64) {
        if let Some(gap) = self.last_arrival.map(|last| now.saturating_duration_since(last)) {
            if (SAME_EXCHANGE..=LONGEST_RHYTHM).contains(&gap) {
                let learnt = 0.8 * self.interval.as_secs_f64() + 0.2 * gap.as_secs_f64();
                self.interval = Duration::from_secs_f64(learnt).clamp(MIN_INTERVAL, MAX_INTERVAL);
            }
        }
        if self.is_idle() {
            self.last_step = now;
        }
        self.last_arrival = Some(now);
        self.pending.0 += dx;
        self.pending.1 += dy;
        self.deadline = now + self.interval.mul_f64(SPREAD);
    }

    /// The share of the pending movement that is due by `now`: what is left, spread evenly
    /// up to the deadline.
    pub fn step(&mut self, now: Instant) -> (f64, f64) {
        if self.is_idle() {
            return (0.0, 0.0);
        }
        let left = self.deadline.saturating_duration_since(self.last_step);
        let elapsed = now.saturating_duration_since(self.last_step);
        self.last_step = now;
        if elapsed >= left {
            return self.flush();
        }
        let share = elapsed.as_secs_f64() / left.as_secs_f64();
        let out = (self.pending.0 * share, self.pending.1 * share);
        self.pending.0 -= out.0;
        self.pending.1 -= out.1;
        out
    }

    /// Everything pending, at once: before a click, so that it lands where the pointer is
    /// headed.
    pub fn flush(&mut self) -> (f64, f64) {
        std::mem::replace(&mut self.pending, (0.0, 0.0))
    }

    pub fn is_idle(&self) -> bool {
        self.pending == (0.0, 0.0)
    }

    /// The learnt gap between radio exchanges.
    #[cfg(test)]
    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// How long each move is spread over.
    pub fn spread(&self) -> Duration {
        self.interval.mul_f64(SPREAD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn learns_the_rhythm_and_ignores_bunches_and_pauses() {
        let t = Instant::now();
        let mut s = Smoother::new(t);
        for i in 0..40 {
            s.push(t + ms(60 * i), 1.0, 0.0);
            // A second move in the same exchange.
            s.push(t + ms(60 * i + 1), 1.0, 0.0);
        }
        // 59 ms from the second move of one exchange to the first of the next.
        let near_59 = |d: Duration| (d.as_secs_f64() * 1000.0 - 59.0).abs() < 0.5;
        assert!(near_59(s.interval()), "{:?}", s.interval());
        s.push(t + ms(60 * 40 + 500), 1.0, 0.0);
        assert!(near_59(s.interval()), "a pause is not the rhythm");
    }

    #[test]
    fn spreads_a_move_evenly_and_finishes_by_the_deadline() {
        let t = Instant::now();
        let mut s = Smoother::new(t);
        // The first interval is 40 ms, spread over 48 ms.
        s.push(t, 48.0, -24.0);
        let mut total = (0.0, 0.0);
        for i in 1..=4 {
            let (x, y) = s.step(t + ms(8 * i));
            assert!((x - 8.0).abs() < 1e-9 && (y + 4.0).abs() < 1e-9, "step {i}: {x} {y}");
            total = (total.0 + x, total.1 + y);
        }
        let (x, y) = s.step(t + ms(100));
        total = (total.0 + x, total.1 + y);
        assert_eq!(total, (48.0, -24.0));
        assert!(s.is_idle());
        assert_eq!(s.step(t + ms(120)), (0.0, 0.0));
    }

    #[test]
    fn steady_moves_give_a_steady_pointer() {
        let t = Instant::now();
        let mut s = Smoother::new(t);
        let mut steps = Vec::new();
        // 10 px every 50 ms, stepped every 10 ms.
        for i in 0..100u64 {
            let now = t + ms(10 * i);
            if i % 5 == 0 {
                s.push(now, 10.0, 0.0);
            }
            steps.push(s.step(now).0);
        }
        // Once settled, every 10 ms step is close to 2 px.
        for (i, x) in steps.iter().enumerate().skip(60) {
            assert!((x - 2.0).abs() < 0.25, "step {i}: {x}");
        }
    }

    #[test]
    fn flush_hands_over_everything() {
        let t = Instant::now();
        let mut s = Smoother::new(t);
        s.push(t, 5.0, 7.0);
        s.step(t + ms(10));
        let (x, y) = s.flush();
        assert!(x > 0.0 && x < 5.0 && y > 0.0 && y < 7.0);
        assert!(s.is_idle());
    }
}
