//! Bounded, ordered Opus playout. Timing is provided by the worker so tests can
//! replay reordering, burst delivery and worker stalls without sleeping.
use super::{newer, PERIOD};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Debug, PartialEq)]
pub enum Step<'a> {
    Silent,
    Frame(Vec<u8>),
    /// A following frame may carry in-band FEC for the missing one.
    Repair(&'a [u8]),
    Conceal,
}

#[derive(Default)]
pub struct Playout {
    queue: VecDeque<(u32, Vec<u8>)>,
    last: Option<u32>,
    repaired: Option<u32>,
    next: Option<u32>,
    missing: u8,
    start: Option<Instant>,
    last_tick: Option<Instant>,
    arrival: Option<(u32, Instant)>,
    variation: f32,
    samples: u8,
    overflow: bool,
}

impl Playout {
    pub fn clear(&mut self) {
        self.queue.clear();
        self.start = None;
        self.next = None;
        self.missing = 0;
        self.arrival = None;
        self.overflow = false;
        // Keep the high-water mark across mute and silence. A new session
        // gets a new Playout, the only time sequence numbers start over.
    }
    pub fn last_played(&self) -> Option<u32> {
        self.last
    }

    fn target(&self) -> usize {
        // Start at 40 ms. Measure spacing only within continuous speech.
        // Set the delay at a talk boundary instead of cutting a word short.
        if self.samples < 25 {
            2
        } else if self.variation < 5. {
            1
        } else if self.variation < 15. {
            2
        } else {
            3
        }
    }

    pub fn push(&mut self, seq: u32, data: &[u8], now: Instant) {
        if self
            .repaired
            .or(self.last)
            .is_some_and(|last| !newer(seq, last))
            || self.queue.iter().any(|(i, _)| *i == seq)
        {
            return;
        }
        if let Some((prev, t)) = self.arrival {
            let dt = now.saturating_duration_since(t);
            if seq == prev.wrapping_add(1) && !dt.is_zero() && dt < Duration::from_millis(90) {
                self.samples = self.samples.saturating_add(1);
                let delta = (dt.as_secs_f32() * 1000. - 20.).abs();
                self.variation += (delta - self.variation) / 16.;
            }
        }
        self.arrival = Some((seq, now));
        if self.queue.is_empty() && self.next.is_none() {
            self.start = Some(now + PERIOD * self.target() as u32);
        }
        let pos = self
            .queue
            .iter()
            .position(|(i, _)| newer(*i, seq))
            .unwrap_or(self.queue.len());
        if self.queue.len() == 6 && pos == 0 {
            return;
        }
        self.queue.insert(pos, (seq, data.to_vec()));
        if self.queue.len() > 6 {
            self.queue.pop_front();
            self.overflow = true;
        }
    }

    pub fn take(&mut self, now: Instant) -> Step<'_> {
        let stalled = self
            .last_tick
            .replace(now)
            .is_some_and(|prev| now.saturating_duration_since(prev) > 5 * PERIOD);
        if self.overflow || stalled {
            // A full queue after a stall would permanently add latency if
            // we kept consuming at the same rate as packets arrive.
            while self.queue.len() > self.target() + 1 {
                self.queue.pop_front();
            }
            self.next = None;
            self.missing = 0;
            self.overflow = false;
        }
        if self.start.is_some_and(|t| now < t) {
            return Step::Silent;
        }
        self.start = None;
        let front = self.queue.front().map(|(seq, _)| *seq);
        if let Some(expected) = self.next {
            let gap = front.map(|seq| seq.wrapping_sub(expected));
            if self.missing < 2 && matches!(gap, None | Some(1..=2)) {
                self.missing += 1;
                self.next = Some(expected.wrapping_add(1));
                // A later frame proves this gap was packet loss. Suppress a
                // late original after using repair data for that position.
                // An empty queue alone may just be a pause in speech.
                if gap.is_some() {
                    self.repaired = Some(expected);
                }
                if gap == Some(1) {
                    if let Some((_, data)) = self.queue.front() {
                        return Step::Repair(data);
                    }
                }
                return Step::Conceal;
            }
        }
        let Some((seq, bytes)) = self.queue.pop_front() else {
            self.next = None;
            self.missing = 0;
            return Step::Silent;
        };
        self.last = Some(seq);
        self.repaired = None;
        self.next = Some(seq.wrapping_add(1));
        self.missing = 0;
        Step::Frame(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_frames_stay_discarded_across_silence_and_wrap() {
        let mut q = Playout::default();
        let t = Instant::now();
        q.push(u32::MAX, &[1], t);
        q.push(0, &[2], t);
        assert_eq!(q.take(t), Step::Silent);
        assert_eq!(q.take(t + 2 * PERIOD), Step::Frame(vec![1]));
        assert_eq!(q.take(t + 3 * PERIOD), Step::Frame(vec![2]));
        for i in 4..10 {
            q.take(t + i * PERIOD);
        }
        q.push(0, &[2], t + 30 * PERIOD);
        q.push(u32::MAX, &[1], t + 30 * PERIOD);
        assert_eq!(q.take(t + 32 * PERIOD), Step::Silent);
        q.push(1, &[3], t + 33 * PERIOD);
        assert_eq!(q.take(t + 35 * PERIOD), Step::Frame(vec![3]));
    }
    #[test]
    fn repair_uses_next_frame_without_consuming_it() {
        let t = Instant::now();
        let mut q = Playout::default();
        q.push(3, &[3], t);
        q.push(1, &[1], t);
        q.push(3, &[3], t);
        assert_eq!(q.take(t + 2 * PERIOD), Step::Frame(vec![1]));
        assert_eq!(q.take(t + 3 * PERIOD), Step::Repair(&[3]));
        q.push(2, &[2], t + 4 * PERIOD);
        assert_eq!(q.take(t + 4 * PERIOD), Step::Frame(vec![3]));
        q.push(2, &[2], t + 5 * PERIOD);
        assert_eq!(q.take(t + 5 * PERIOD), Step::Conceal);
        assert_eq!(q.take(t + 6 * PERIOD), Step::Conceal);
        assert_eq!(q.take(t + 7 * PERIOD), Step::Silent);
    }
    #[test]
    fn stable_audio_reduces_delay_and_stalls_do_not_build_backlog() {
        let t = Instant::now();
        let mut q = Playout::default();
        for i in 0..50 {
            q.push(i, &[i as u8], t + i * PERIOD);
            q.take(t + i * PERIOD);
        }
        assert_eq!(q.target(), 1);
        for i in 50..68 {
            q.push(i, &[i as u8], t + 67 * PERIOD);
        }
        assert_eq!(q.take(t + 67 * PERIOD), Step::Frame(vec![66]));
        assert_eq!(q.take(t + 68 * PERIOD), Step::Frame(vec![67]));
        for i in 69..75 {
            q.take(t + i * PERIOD);
        }
        q.push(68, &[68], t + 80 * PERIOD);
        assert_eq!(q.take(t + 81 * PERIOD), Step::Frame(vec![68]));
    }
}
