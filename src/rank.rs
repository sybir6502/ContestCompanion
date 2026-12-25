//! Which station to call next: expected gain per minute.
//!
//! The final score is points x multipliers, so one more multiplier is worth
//! as many points as an average multiplier has at the end of the contest,
//! `P/M`. That turns every contact into points, and dividing by the time it
//! is likely to take (failed calls included) gives a rate to sort by.

use crate::cty::Cty;
use crate::log::Log;
use crate::rules::band;

/// A station calling CQ, as the skimmer knows it.
#[derive(Clone, Debug)]
pub struct Station {
    pub call: String,
    pub freq_hz: f64,
    pub snr_db: f32,
    /// Last time its call was read here.
    pub last_heard: f64,
    /// Its exchange as overheard in its other contacts.
    pub exch: Option<String>,
    /// Stations that answered its recent CQs.
    pub callers: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Outlook {
    /// Expected result of the whole contest, used until there is enough of
    /// a log to extrapolate.
    pub goal_points: f64,
    pub goal_mults: f64,
    /// Part of the operating time that has passed, 0..1.
    pub done: f64,
}

impl Outlook {
    /// Points one more multiplier is worth at the end of the contest.
    pub fn mult_value(&self, points: u32, mults: u32) -> f64 {
        // The goal weighs as much as the first tenth of the contest.
        const W: f64 = 0.1;
        let f = self.done.clamp(0.0, 1.0);
        let p = (W * self.goal_points + points as f64) / (W + f);
        // New multipliers get rarer: they grow with the root of the time.
        let (w, g) = (W.sqrt(), f.sqrt());
        let m = ((w * self.goal_mults + mults as f64) / (w + g)).max(mults as f64).max(1.0);
        p / m
    }
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub station: Station,
    pub points: u32,
    pub new_mults: Vec<String>,
    /// Chance that a call leads to a contact.
    pub chance: f64,
    /// Gain per minute, in points.
    pub rate: f64,
}

/// Seconds: tuning and waiting for the contact in progress to end, a
/// contact, a call that lost to somebody else's (their contact goes first).
/// From the recording of 2026-12-19: a running station needs 23 s from one
/// TU to the next (median of about a thousand contacts).
pub const T_TUNE: f64 = 4.0 + T_QSO / 2.0;
pub const T_QSO: f64 = 23.0;
pub const T_FAIL: f64 = 23.0;
/// A station not heard for this long is probably gone (time constant).
pub const T_GONE: f64 = 180.0;

/// Chance to work a station with one call. The numbers are a guess until
/// there are real contacts to fit them to: how strong it is here says
/// something about how strong we are there, and others calling reduce it.
fn chance(s: &Station, now: f64) -> f64 {
    let reach = 0.3 + 0.65 / (1.0 + (-(s.snr_db as f64 - 15.0) / 5.0).exp());
    let there = (-(now - s.last_heard).max(0.0) / T_GONE).exp();
    reach * there / (1.0 + 0.5 * s.callers as f64)
}

/// Stations worth calling, best first.
pub fn rank(stations: &[Station], log: &Log, cty: &Cty, outlook: &Outlook, now: f64) -> Vec<Choice> {
    let mv = outlook.mult_value(log.points, log.mult_count());
    let mut v: Vec<Choice> = stations
        .iter()
        .filter(|s| log.contest.allows(s.freq_hz) && !log.is_dupe(now, s.freq_hz, &s.call))
        .filter_map(|s| {
            let (p, b) = (cty.lookup(&s.call)?, band(s.freq_hz)?);
            log.contest.field(&log.me, p)?;
            let points = log.contest.points(&log.me, p, b, now);
            let new_mults = log.new_mults(s.freq_hz, &s.call, p, s.exch.as_deref());
            let gain = points as f64 + mv * new_mults.len() as f64;
            let c = chance(s, now);
            let time = T_TUNE + c * T_QSO + (1.0 - c) * T_FAIL;
            (gain > 0.0).then(|| Choice { station: s.clone(), points, new_mults, chance: c, rate: 60.0 * gain * c / time })
        })
        .collect();
    v.sort_by(|a, b| b.rate.total_cmp(&a.rate).then_with(|| a.station.call.cmp(&b.station.call)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cty::SAMPLE;
    use crate::log::Qso;
    use crate::rules::Contest;

    fn st(call: &str, snr_db: f32, last_heard: f64) -> Station {
        Station { call: call.into(), freq_hz: 7_020e3, snr_db, last_heard, exch: None, callers: 0 }
    }

    #[test]
    fn order_of_calling() {
        let cty = Cty::parse(SAMPLE);
        let mut log = Log::new(Contest::Cqww, cty.lookup("SQ5TK").unwrap().clone());
        let o = Outlook { goal_points: 1000.0, goal_mults: 150.0, done: 0.0 };
        let t = 1_797_688_876.0;
        let calls = |log: &Log, s: &[Station]| rank(s, log, &cty, &o, t).into_iter().map(|c| c.station.call).collect::<Vec<_>>();
        // Another continent is worth more; the own country only its multipliers.
        assert_eq!(calls(&log, &[st("SP4Z", 30.0, t), st("DL1A", 30.0, t), st("JA1A", 30.0, t)]), ["JA1A", "DL1A", "SP4Z"]);
        log.add(&cty, Qso { t, freq_hz: 7_010e3, call: "DL1A".into(), sent: "15".into(), rcvd: "14".into() });
        // A worked station is out, a new multiplier goes before an old one.
        assert_eq!(calls(&log, &[st("DL1A", 30.0, t), st("DL2A", 30.0, t), st("9A1A", 30.0, t)]), ["9A1A", "DL2A"]);
        // Of equals: the one still there, and the louder one.
        assert_eq!(calls(&log, &[st("DL2A", 30.0, t - 300.0), st("DL3A", 5.0, t), st("DL4A", 30.0, t)]), ["DL4A", "DL3A", "DL2A"]);
        // No points and no new multiplier: not worth a call.
        log.add(&cty, Qso { t, freq_hz: 7_010e3, call: "SP4Z".into(), sent: "15".into(), rcvd: "15".into() });
        assert!(calls(&log, &[st("SP5A", 30.0, t)]).is_empty());
    }

    #[test]
    fn value_of_a_multiplier() {
        let o = |done| Outlook { goal_points: 1000.0, goal_mults: 100.0, done };
        assert!((o(0.0).mult_value(0, 0) - 10.0).abs() < 0.01);
        // At the end it is what the log says, nearly.
        let v = o(1.0).mult_value(2000, 100);
        assert!((17.0..21.0).contains(&v), "{v}");
    }
}
