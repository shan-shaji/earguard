//! Decides when to alert.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reading {
    /// Playing through headphones at or above the threshold (estimated dB).
    Loud(f64),
    /// Volume is above the threshold, but nothing is audible.
    Paused,
    /// Below the threshold, or not on headphones.
    Safe,
}

pub struct Monitor {
    sustain: Duration,
    remind: Duration,
    loud_since: Option<Instant>,
    last_alert: Option<Instant>,
}

impl Monitor {
    pub fn new(sustain: Duration, remind: Duration) -> Self {
        Self {
            sustain,
            remind,
            loud_since: None,
            last_alert: None,
        }
    }

    /// Returns the level to alert about, if an alert is due.
    pub fn update(&mut self, reading: Reading, now: Instant) -> Option<f64> {
        let db = match reading {
            Reading::Loud(db) => db,
            // Keep last_alert, so pausing between tracks does not re-alert early.
            Reading::Paused => {
                self.loud_since = None;
                return None;
            }
            Reading::Safe => {
                self.loud_since = None;
                self.last_alert = None;
                return None;
            }
        };
        let since = *self.loud_since.get_or_insert(now);
        let sustained = now.duration_since(since) >= self.sustain;
        let due = self
            .last_alert
            .is_none_or(|t| now.duration_since(t) >= self.remind);
        if sustained && due {
            self.last_alert = Some(now);
            return Some(db);
        }
        None
    }
}

/// NIOSH daily limit: 8 hours at 85 dBA, halving for every 3 dB above.
fn safe_minutes_per_day(db: f64) -> f64 {
    (480.0 / 2f64.powf((db - 85.0) / 3.0)).min(1440.0)
}

pub fn message(device: &str, db: f64) -> String {
    let mins = safe_minutes_per_day(db);
    let limit = if mins >= 120.0 {
        format!("{:.0} hours", mins / 60.0)
    } else if mins >= 1.5 {
        format!("{mins:.0} minutes")
    } else {
        "1 minute".into()
    };
    format!(
        "{device} is at about {db:.0} dB. At this volume, try to listen for less than about {limit} a day in total."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_timing() {
        let start = Instant::now();
        let mut m = Monitor::new(Duration::from_secs(5), Duration::from_secs(600));
        let mut at = |s, r| m.update(r, start + Duration::from_secs(s)).is_some();
        let loud = Reading::Loud(90.0);

        assert!(!at(0, loud));
        assert!(at(5, loud), "alerts once sustained");
        assert!(!at(7, loud), "does not repeat immediately");
        assert!(!at(10, Reading::Paused));
        assert!(!at(12, loud));
        assert!(!at(20, loud), "a pause does not re-alert early");
        assert!(at(605, loud), "reminds after the interval");
        assert!(!at(610, Reading::Safe));
        assert!(!at(612, loud));
        assert!(at(617, loud), "turning it down then up alerts again");
    }

    #[test]
    fn exposure_limits() {
        assert_eq!(safe_minutes_per_day(85.0), 480.0);
        assert_eq!(safe_minutes_per_day(100.0), 15.0);
        assert!(message("X", 100.0).contains("15 minutes"));
        assert!(message("X", 85.0).contains("8 hours"));
    }
}
