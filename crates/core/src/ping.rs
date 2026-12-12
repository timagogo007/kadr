//! Explicit ICMP diagnostics. No DNS, addresses or native handles are exposed here.
use crate::diagnostics::thresholds::{BACKGROUND_BYTES_PER_SECOND, GATEWAY_JITTER_MS};
use kadr_platform::{EchoEndpoint, EchoSeries, EpicSubregion, Icmp, PlatformError, Result};
use serde::Serialize;
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub const PACKETS: usize = 50; // Epic's documented sample size.
const INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Sample {
    Measured { readings: Readings },
    NoReplies { sent: usize },
    DnsUnavailable,
    Unavailable,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Readings {
    pub sent: usize,
    pub received: usize,
    pub average_ms: f64,
    pub min_ms: u32,
    pub max_ms: u32,
    pub jitter_ms: Option<f64>,
    pub loss_percent: f64,
}

impl Sample {
    fn summarize(rounds: &[Option<u32>; PACKETS]) -> Self {
        let mut received = 0;
        let (mut sum, mut min_ms, mut max_ms) = (0u64, u32::MAX, 0);
        let (mut variation, mut pairs) = (0u64, 0);
        let mut previous: Option<u32> = None;
        for &round in rounds {
            if let Some(ms) = round {
                received += 1;
                sum += u64::from(ms);
                min_ms = min_ms.min(ms);
                max_ms = max_ms.max(ms);
                if let Some(prev) = previous {
                    variation += u64::from(prev.abs_diff(ms));
                    pairs += 1;
                }
            }
            // Jitter is the mean absolute RTT difference between adjacent replies.
            // A lost packet breaks the pair; it isn't a zero or a timeout RTT.
            previous = round;
        }
        if received == 0 {
            return Self::NoReplies { sent: PACKETS };
        }
        Self::Measured {
            readings: Readings {
                sent: PACKETS,
                received,
                average_ms: sum as f64 / received as f64,
                min_ms,
                max_ms,
                jitter_ms: (pairs != 0).then(|| variation as f64 / f64::from(pairs)),
                loss_percent: 100.0 * (PACKETS - received) as f64 / PACKETS as f64,
            },
        }
    }

    pub fn gateway_warning(&self) -> bool {
        matches!(self, Self::Measured { readings: r } if r.received < r.sent || r.jitter_ms.is_some_and(|ms| ms > f64::from(GATEWAY_JITTER_MS)))
    }
}

pub fn traffic_warning(bytes_per_second: Option<u64>) -> bool {
    bytes_per_second.is_some_and(|rate| rate >= BACKGROUND_BYTES_PER_SECOND)
}

fn take_samples(
    mut probe: impl FnMut() -> Result<Option<u32>>,
    mut pause: impl FnMut(Instant),
) -> Sample {
    let mut rounds = [None; PACKETS];
    for (index, round) in rounds.iter_mut().enumerate() {
        let start = Instant::now();
        match probe() {
            Ok(value) => *round = value,
            Err(_) => return Sample::Unavailable,
        }
        if index + 1 < PACKETS {
            pause(start);
        }
    }
    Sample::summarize(&rounds)
}

pub fn measure(series: Result<Box<dyn EchoSeries>>) -> Sample {
    match series {
        Ok(mut series) => take_samples(
            || series.probe(),
            |start| thread::sleep(INTERVAL.saturating_sub(start.elapsed())),
        ),
        Err(PlatformError::NameResolution) => Sample::DnsUnavailable,
        Err(_) => Sample::Unavailable,
    }
}

#[derive(Debug, Serialize)]
pub struct Reading {
    pub id: EpicSubregion,
    pub sample: Sample,
}

#[derive(Debug, Serialize)]
pub struct RegionalReport {
    pub results: Vec<Reading>,
    pub best: Option<EpicSubregion>,
}

pub fn test_epic<P: Icmp>(
    factory: impl Fn() -> P + Sync,
    publish: impl FnMut(&Reading),
) -> RegionalReport {
    run_parallel(
        |id| measure(factory().open_echo(EchoEndpoint::Epic(id))),
        publish,
    )
}

fn run_parallel(
    run: impl Fn(EpicSubregion) -> Sample + Sync,
    mut publish: impl FnMut(&Reading),
) -> RegionalReport {
    let mut results = thread::scope(|scope| {
        let (send, recv) = mpsc::channel();
        for id in EpicSubregion::ALL {
            let worker = send.clone();
            let run = &run;
            if thread::Builder::new()
                .spawn_scoped(scope, move || {
                    let sample = run(id);
                    let _ = worker.send(Reading { id, sample });
                })
                .is_err()
            {
                let _ = send.send(Reading {
                    id,
                    sample: Sample::Unavailable,
                });
            }
        }
        drop(send);
        recv.into_iter()
            .inspect(|reading| publish(reading))
            .collect::<Vec<_>>()
    });
    results.sort_unstable_by_key(|reading| reading.id);
    RegionalReport {
        best: recommend(&results),
        results,
    }
}

fn recommend(results: &[Reading]) -> Option<EpicSubregion> {
    let mut valid = results.iter().filter_map(|r| match &r.sample {
        Sample::Measured { readings } if readings.received == PACKETS => {
            Some((r.id, readings.average_ms))
        }
        _ => None,
    });
    let first = valid.next()?;
    let second = valid.next()?;
    // Do not claim to compare regions from a single loss-free endpoint.
    let mut best = first;
    let mut tied = false;
    for candidate in std::iter::once(second).chain(valid) {
        match candidate.1.total_cmp(&best.1) {
            std::cmp::Ordering::Less => {
                best = candidate;
                tied = false;
            }
            std::cmp::Ordering::Equal => tied = true,
            std::cmp::Ordering::Greater => {}
        }
    }
    (!tied).then_some(best.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeSet, sync::Barrier};

    #[test]
    fn stats_keep_loss_separate_from_rtt_and_do_not_span_gaps() {
        let mut rounds = [None; PACKETS];
        rounds[..4].copy_from_slice(&[Some(0), Some(10), None, Some(20)]);
        let Sample::Measured { readings: r } = Sample::summarize(&rounds) else {
            panic!("measured")
        };
        assert_eq!((r.received, r.min_ms, r.max_ms), (3, 0, 20));
        assert_eq!(
            (r.average_ms, r.jitter_ms, r.loss_percent),
            (10.0, Some(10.0), 94.0)
        );
        assert_eq!(
            Sample::summarize(&[None; PACKETS]),
            Sample::NoReplies { sent: PACKETS }
        );
        assert!(!Sample::summarize(&[None; PACKETS]).gateway_warning());
        assert!(Sample::Measured { readings: r }.gateway_warning());
        let mut sparse = [None; PACKETS];
        sparse[2] = Some(40);
        sparse[5] = Some(80);
        assert!(
            matches!(Sample::summarize(&sparse), Sample::Measured { readings } if readings.jitter_ms.is_none())
        );
    }

    #[test]
    fn packet_budget_and_native_errors() {
        let mut n = 0;
        let sample = take_samples(
            || {
                n += 1;
                Ok(None)
            },
            |_| {},
        );
        assert_eq!(n, 50);
        assert_eq!(sample, Sample::NoReplies { sent: 50 });
        let mut n = 0;
        assert_eq!(
            take_samples(
                || {
                    n += 1;
                    if n == 2 {
                        Err(PlatformError::Unavailable)
                    } else {
                        Ok(Some(10))
                    }
                },
                |_| {}
            ),
            Sample::Unavailable
        );
        assert_eq!(n, 2);
        assert_eq!(
            measure(Err(PlatformError::NameResolution)),
            Sample::DnsUnavailable
        );
    }

    #[test]
    fn fixed_endpoints_run_independently_and_publish_once() {
        let barrier = Barrier::new(EpicSubregion::ALL.len());
        let mut updates = BTreeSet::new();
        let report = run_parallel(
            |id| {
                barrier.wait();
                if id == EpicSubregion::Tokyo {
                    Sample::DnsUnavailable
                } else {
                    Sample::summarize(
                        &[Some(if id == EpicSubregion::Sydney { 10 } else { 25 }); PACKETS],
                    )
                }
            },
            |r| assert!(updates.insert(r.id)),
        );
        assert_eq!(report.best, Some(EpicSubregion::Sydney));
        assert_eq!(updates, BTreeSet::from(EpicSubregion::ALL));
        let hosts: BTreeSet<_> = updates.iter().map(|id| id.hostname()).collect();
        assert_eq!(hosts.len(), updates.len());
        assert!(
            hosts
                .iter()
                .all(|host| host.starts_with("ping-") && host.ends_with(".ds.on.epicgames.com"))
        );
    }

    #[test]
    fn recommendation_requires_a_unique_lossless_winner_and_a_comparison() {
        let reading = |id, ms| Reading {
            id,
            sample: Sample::summarize(&[Some(ms); PACKETS]),
        };
        let a = || reading(EpicSubregion::Bahrain, 30);
        let mut rounds = [Some(10); PACKETS];
        rounds[0] = None;
        let lossy = Reading {
            id: EpicSubregion::Mexico,
            sample: Sample::summarize(&rounds),
        };
        assert_eq!(recommend(&[a(), lossy]), None);
        assert_eq!(recommend(&[a(), reading(EpicSubregion::Iowa, 30)]), None);
        assert_eq!(
            recommend(&[a(), reading(EpicSubregion::Iowa, 50)]),
            Some(EpicSubregion::Bahrain)
        );
        assert!(!traffic_warning(None));
        assert!(traffic_warning(Some(1_000_000)));
    }
}
