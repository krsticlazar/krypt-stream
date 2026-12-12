//! Joins fragments from the current media stream and reports completed or lost frames.
//! The caller supplies monotonic arrival times and advances the clock during idle periods.

use std::time::Duration;

use crate::protocol::media::{Header, decode_datagram};

const FRAME_TIMEOUT: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq, Eq)]
pub struct Frame {
    pub counter: u64,
    pub timestamp_us: u64,
    pub is_idr: bool,
    pub bytes: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DropReason {
    Timeout,
    Superseded,
    Metadata,
    Duplicate,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Completed(Frame),
    Dropped { counter: u64, reason: DropReason },
    Gap { first_missing: u64, count: u64 },
}

struct PendingFrame {
    header: Header,
    started_at: Duration,
    fragments: Vec<Option<Vec<u8>>>,
    remaining: usize,
}

#[derive(Default)]
pub struct Reassembler {
    // Keep this counter even after its frame completes or is dropped.
    latest: Option<u64>,
    pending: Option<PendingFrame>,
}

impl Reassembler {
    pub fn deadline(&self) -> Option<Duration> {
        self.pending.as_ref()?.started_at.checked_add(FRAME_TIMEOUT)
    }

    pub fn expire(&mut self, now: Duration) -> Option<Event> {
        if self.deadline().is_some_and(|deadline| now >= deadline) {
            self.drop_pending(DropReason::Timeout)
        } else {
            None
        }
    }

    /// Pass only datagrams from the agreed socket and peer. Malformed packets are ignored.
    pub fn receive(&mut self, bytes: &[u8], now: Duration) -> Vec<Event> {
        let mut events = Vec::new();
        events.extend(self.expire(now));
        let Ok((header, payload)) = decode_datagram(bytes) else {
            return events;
        };
        let counter = header.frame_counter;
        if let Some(latest) = self.latest {
            if counter < latest || (counter == latest && self.pending.is_none()) {
                return events;
            }
            if counter > latest {
                events.extend(self.drop_pending(DropReason::Superseded));
                let count = counter - latest - 1;
                if count > 0 {
                    events.push(Event::Gap {
                        first_missing: latest + 1,
                        count,
                    });
                }
            }
        }

        self.latest = Some(counter);
        let pending = self.pending.get_or_insert_with(|| {
            let count = usize::from(header.frag_count);
            PendingFrame {
                header,
                started_at: now,
                fragments: vec![None; count],
                remaining: count,
            }
        });

        if header.frag_count != pending.header.frag_count
            || header.timestamp_us != pending.header.timestamp_us
            || header.flags != pending.header.flags
        {
            events.extend(self.drop_pending(DropReason::Metadata));
            return events;
        }
        let slot = &mut pending.fragments[usize::from(header.frag_index)];
        if let Some(previous) = slot {
            if previous != payload {
                events.extend(self.drop_pending(DropReason::Duplicate));
            }
            return events;
        }

        *slot = Some(payload.to_vec());
        pending.remaining -= 1;
        if pending.remaining == 0 {
            let completed = self.pending.take().unwrap();
            let mut bytes =
                Vec::with_capacity(completed.fragments.iter().flatten().map(Vec::len).sum());
            for fragment in completed.fragments.into_iter().flatten() {
                bytes.extend_from_slice(&fragment);
            }
            events.push(Event::Completed(Frame {
                counter,
                timestamp_us: header.timestamp_us,
                is_idr: header.flags == 1,
                bytes,
            }));
        }
        events
    }

    fn drop_pending(&mut self, reason: DropReason) -> Option<Event> {
        let counter = self.pending.take()?.header.frame_counter;
        Some(Event::Dropped { counter, reason })
    }
}
