//! Counts media activity in complete, one-second buckets anchored at port exchange.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::{protocol::control::Stats, video::RgbaFrame};

const SECOND: Duration = Duration::from_secs(1);

pub(super) struct MediaStats(Mutex<Buckets>);

struct Buckets {
    deadline: Instant,
    current: Stats,
    complete: VecDeque<Stats>,
}

impl MediaStats {
    pub(super) fn new(started: Instant) -> Self {
        Self(Mutex::new(Buckets {
            deadline: started + SECOND,
            current: Stats {
                frames: 0,
                udp_bytes: 0,
                dropped_frames: 0,
                width: 0,
                height: 0,
            },
            complete: VecDeque::new(),
        }))
    }

    pub(super) fn datagram(&self, len: usize) {
        self.update(|stats| stats.udp_bytes = stats.udp_bytes.saturating_add(len as u32));
    }

    pub(super) fn dropped(&self, count: u64) {
        let count = count.min(u64::from(u32::MAX)) as u32;
        self.update(|stats| stats.dropped_frames = stats.dropped_frames.saturating_add(count));
    }

    pub(super) fn decoded(&self, frame: &RgbaFrame) {
        self.dimensions(frame.width, frame.height);
    }

    pub(super) fn dimensions(&self, width: u16, height: u16) {
        self.update(|stats| (stats.width, stats.height) = (width, height));
    }

    pub(super) fn completed_frame(&self) {
        self.update(|stats| stats.frames = stats.frames.saturating_add(1));
    }

    pub(super) fn next_complete(&self) -> Option<Stats> {
        let mut buckets = self.0.lock().unwrap();
        buckets.roll();
        buckets.complete.pop_front()
    }

    fn update(&self, record: impl FnOnce(&mut Stats)) {
        let mut buckets = self.0.lock().unwrap();
        buckets.roll();
        record(&mut buckets.current);
    }
}

impl Buckets {
    fn roll(&mut self) {
        let now = Instant::now();
        while now >= self.deadline {
            self.complete.push_back(self.current);
            self.current.frames = 0;
            self.current.udp_bytes = 0;
            self.current.dropped_frames = 0;
            self.deadline += SECOND;
        }
    }
}
