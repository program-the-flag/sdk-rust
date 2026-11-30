use program_the_flag_protocol::{ConnectionSamples, MAX_CONNECTION_SAMPLES};
use std::{collections::BTreeMap, time::Duration};
use tokio::time::Instant;

const INTERVAL: Duration = Duration::from_secs(2);

pub(super) struct ConnectionMetrics {
    pending: BTreeMap<u64, Instant>,
    samples: ConnectionSamples,
    previous_snapshot: Option<Instant>,
    score_break: bool,
    report_at: Instant,
}

impl ConnectionMetrics {
    pub(super) fn new() -> Self {
        Self {
            pending: BTreeMap::new(),
            samples: ConnectionSamples::default(),
            previous_snapshot: None,
            score_break: false,
            report_at: Instant::now() + INTERVAL,
        }
    }

    pub(super) fn sent(&mut self, sequence: u64, now: Instant) {
        self.pending.insert(sequence, now);
        if self.pending.len() > 640 {
            self.pending.pop_first();
        }
    }

    pub(super) fn ack(&mut self, sequence: u64, now: Instant, accepted: bool) {
        if let Some(sent) = self.pending.remove(&sequence)
            && accepted
            && now.duration_since(sent) <= Duration::from_secs(10)
            && self.samples.ack_ms.len() < MAX_CONNECTION_SAMPLES
        {
            self.samples
                .ack_ms
                .push(milliseconds(now.duration_since(sent)));
        }
    }

    pub(super) fn snapshot(&mut self, running: bool, now: Instant) {
        if !running || self.score_break {
            self.reset_snapshot();
            return;
        }
        if let Some(previous) = self.previous_snapshot.replace(now)
            && self.samples.state_gap_ms.len() < MAX_CONNECTION_SAMPLES
        {
            self.samples
                .state_gap_ms
                .push(milliseconds(now.duration_since(previous)));
        }
    }

    pub(super) fn reset_snapshot(&mut self) {
        self.previous_snapshot = None;
    }

    pub(super) fn countdown(&mut self, active: bool) {
        self.score_break = active;
        self.reset_snapshot();
    }

    pub(super) fn take_report(&mut self, now: Instant) -> Option<ConnectionSamples> {
        if now < self.report_at {
            return None;
        }
        self.report_at = now + INTERVAL;
        if self.samples.ack_ms.is_empty() && self.samples.state_gap_ms.is_empty() {
            return None;
        }
        Some(std::mem::take(&mut self.samples))
    }
}

fn milliseconds(value: Duration) -> u16 {
    ((value.as_micros() + 500) / 1_000).min(u128::from(u16::MAX)) as u16
}
