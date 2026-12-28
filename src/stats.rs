//! The numbers of a System tile, and how they are written.
use crate::layout::Metric;
use std::collections::VecDeque;

/// How many samples a line shows.
pub const LENGTH: usize = 60;

/// One value for each metric, in the order of `Metric::ALL`. None where this PC doesn't tell.
///
/// Percent for loads, degrees Celsius for temperatures, bytes per second for the network.
pub type Sample = [Option<f32>; Metric::ALL.len()];

#[derive(Default)]
pub struct History {
    samples: VecDeque<Sample>,
}

impl History {
    pub fn push(&mut self, s: Sample) {
        if self.samples.len() == LENGTH {
            self.samples.pop_front();
        }
        self.samples.push_back(s);
    }

    /// None before the first sample. Some(None) when the PC doesn't tell.
    pub fn latest(&self, m: Metric) -> Option<Option<f32>> {
        self.samples.back().map(|s| s[m as usize])
    }

    /// The line of a metric, oldest first, from 0 to 1. The newest value is always at the end.
    pub fn line(&self, m: Metric) -> Vec<f32> {
        let values = || self.samples.iter().filter_map(|s| s[m as usize]);
        // The network has no upper limit, so its line is relative to its peak. A trickle stays low.
        let top = match m {
            Metric::Network => values().fold(100_000.0, f32::max),
            _ => 100.0,
        };
        values().map(|v| (v / top).clamp(0.0, 1.0)).collect()
    }
}

pub fn format(m: Metric, value: f32) -> String {
    match m {
        Metric::GpuTemp | Metric::SystemTemp => format!("{value:.0}°C"),
        Metric::Network => match value {
            v if v < 999.5 => format!("{v:.0} B/s"),
            v if v < 999_500.0 => format!("{:.0} KB/s", v / 1e3),
            v if v < 9_950_000.0 => format!("{:.1} MB/s", v / 1e6),
            v => format!("{:.0} MB/s", v / 1e6),
        },
        _ => format!("{:.0}%", value.clamp(0.0, 100.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_samples() {
        let mut h = History::default();
        assert_eq!(h.latest(Metric::Cpu), None);
        for i in 0..100 {
            let mut s = Sample::default();
            s[Metric::Cpu as usize] = Some(i as f32);
            h.push(s);
        }
        let line = h.line(Metric::Cpu);
        assert_eq!((line.len(), line[0], line[59]), (60, 0.40, 0.99));
        assert_eq!((h.latest(Metric::Cpu), h.latest(Metric::Gpu)), (Some(Some(99.0)), Some(None)));
        assert!(h.line(Metric::Gpu).is_empty());
    }

    #[test]
    fn metrics_are_in_the_order_of_the_list() {
        for (i, m) in Metric::ALL.into_iter().enumerate() {
            assert_eq!(m as usize, i);
        }
    }

    #[test]
    fn writes_values() {
        assert_eq!(format(Metric::Cpu, 17.6), "18%");
        assert_eq!(format(Metric::GpuTemp, 54.4), "54°C");
        let net = |v| format(Metric::Network, v);
        assert_eq!([net(12.0), net(45_300.0), net(1_240_000.0), net(52e6)], ["12 B/s", "45 KB/s", "1.2 MB/s", "52 MB/s"]);
    }
}
