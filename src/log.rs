//! Contest log: duplicates, score, Cabrillo.

use crate::cty::{Cty, Place};
use crate::rules::{BANDS, Contest, band};
use anyhow::{Context, Result};
use std::collections::HashSet;
use std::path::Path;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Qso {
    pub t: f64,
    pub freq_hz: f64,
    pub call: String,
    /// Sent and received, without the report.
    pub sent: String,
    pub rcvd: String,
}

pub struct Log {
    pub contest: Contest,
    pub me: Place,
    pub qsos: Vec<Qso>,
    /// Band, part of the contest, call.
    worked: HashSet<(usize, i64, String)>,
    /// Band (0 where multipliers count once for all bands), multiplier.
    mults: HashSet<(usize, String)>,
    pub points: u32,
}

impl Log {
    pub fn new(contest: Contest, me: Place) -> Log {
        Log { contest, me, qsos: Vec::new(), worked: HashSet::new(), mults: HashSet::new(), points: 0 }
    }

    pub fn is_dupe(&self, t: f64, freq_hz: f64, call: &str) -> bool {
        band(freq_hz).is_some_and(|b| self.worked.contains(&(b, self.contest.stage(t), call.to_string())))
    }

    fn mult_band(&self, b: usize) -> usize {
        if self.contest.mults_per_band() { b } else { 0 }
    }

    /// Multipliers this contact would add.
    pub fn new_mults(&self, freq_hz: f64, call: &str, p: &Place, exch: Option<&str>) -> Vec<String> {
        let Some(b) = band(freq_hz) else { return Vec::new() };
        let b = self.mult_band(b);
        let mut m = self.contest.mults(call, p, exch);
        m.retain(|m| !self.mults.contains(&(b, m.clone())));
        m
    }

    /// Log a contact. A duplicate is kept in the log and counts for nothing.
    pub fn add(&mut self, cty: &Cty, q: Qso) {
        if let (Some(b), Some(p)) = (band(q.freq_hz), cty.lookup(&q.call))
            && self.contest.allows(q.freq_hz)
            && self.worked.insert((b, self.contest.stage(q.t), q.call.clone()))
            && self.contest.field(&self.me, p).is_some()
        {
            let rcvd = Some(q.rcvd.as_str()).filter(|r| !r.is_empty());
            self.points += self.contest.points(&self.me, &q.call, p, rcvd, b, q.t);
            for m in self.contest.mults(&q.call, p, rcvd) {
                self.mults.insert((self.mult_band(b), m));
            }
        }
        self.qsos.push(q);
    }

    /// Take back the last contact.
    pub fn undo(&mut self, cty: &Cty) -> Option<Qso> {
        let mut all = std::mem::take(&mut self.qsos);
        let last = all.pop();
        *self = Log::new(self.contest, self.me.clone());
        all.into_iter().for_each(|q| self.add(cty, q));
        last
    }

    /// Contacts saved before, one JSON object per line.
    pub fn load(&mut self, cty: &Cty, path: &Path) -> Result<()> {
        for l in std::fs::read_to_string(path)?.lines().filter(|l| !l.trim().is_empty()) {
            self.add(cty, serde_json::from_str(l).with_context(|| format!("{}: {l}", path.display()))?);
        }
        Ok(())
    }

    /// Save all of it, and the same as Cabrillo next to it. The old file
    /// stays whole until the new one is.
    pub fn save(&self, path: &Path, mycall: &str) -> Result<()> {
        let mut s = String::new();
        for q in &self.qsos {
            s += &serde_json::to_string(q)?;
            s.push('\n');
        }
        for (p, text) in [(path.to_path_buf(), s), (path.with_extension("cbr"), self.cabrillo(mycall, ""))] {
            let new = p.with_extension("new");
            std::fs::write(&new, text).with_context(|| new.display().to_string())?;
            std::fs::rename(&new, &p)?;
        }
        Ok(())
    }

    pub fn mult_count(&self) -> u32 {
        self.mults.len() as u32
    }

    pub fn score(&self) -> u32 {
        self.points * self.mult_count()
    }

    pub fn cabrillo(&self, mycall: &str, category: &str) -> String {
        let name = match self.contest {
            Contest::Cqww => "CQ-WW-CW",
            Contest::Arrldx => "ARRL-DX-CW",
            Contest::Spdx => "SPDXC",
            Contest::Ttc => "TTC-SPCWC",
            Contest::Ninea => "9A-DX", // not checked: the rules do not name it
            Contest::Xmas => "XMAS", // from contestcalendar.com: the rules do not name it
            Contest::Wpx => "CQ-WPX-CW",
            Contest::Iaru => "IARU-HF", // the same
        };
        let mut s = format!(
            "START-OF-LOG: 3.0\nCONTEST: {name}\nCALLSIGN: {mycall}\nCATEGORY-ASSISTED: ASSISTED\n{category}CLAIMED-SCORE: {}\nCREATED-BY: ContestCompanion {}\n",
            self.score(),
            env!("CARGO_PKG_VERSION")
        );
        for q in &self.qsos {
            let (date, time) = utc(q.t);
            s += &format!(
                "QSO: {:5.0} CW {date} {time} {mycall:<13} 599 {:<6} {:<13} 599 {:<6}\n",
                q.freq_hz / 1e3,
                q.sent,
                q.call,
                q.rcvd
            );
        }
        s + "END-OF-LOG:\n"
    }

    pub fn summary(&self) -> String {
        let mut s = String::new();
        for (i, b) in BANDS.iter().enumerate() {
            let n = self.worked.iter().filter(|w| w.0 == i).count();
            if n > 0 {
                s += &format!("{}: {n} QSO. ", b.0);
            }
        }
        s + &format!("{} pts x {} = {}", self.points, self.mult_count(), self.score())
    }
}

/// UTC time as YYYYMMDD_HHMMSS.
fn utc_stamp(t: f64) -> String {
    let s = t.round() as i64;
    let (days, sod) = (s.div_euclid(86400), s.rem_euclid(86400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}_{:02}{:02}{:02}", sod / 3600, sod % 3600 / 60, sod % 60)
}

/// "2026-12-19", "1401"
pub fn utc(t: f64) -> (String, String) {
    let s = utc_stamp(t);
    (format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..8]), s[9..13].to_string())
}

/// "14:01:16"
pub fn utc_hms(t: f64) -> String {
    let s = utc_stamp(t);
    format!("{}:{}:{}", &s[9..11], &s[11..13], &s[13..15])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cty::SAMPLE;

    #[test]
    fn counts_the_score() {
        let c = Cty::parse(SAMPLE);
        let mut l = Log::new(Contest::Cqww, c.lookup("SQ5TK").unwrap().clone());
        let q = |f: f64, call: &str, r: &str| Qso { t: 1_797_688_876.0, freq_hz: f, call: call.into(), sent: "15".into(), rcvd: r.into() };
        assert_eq!(l.new_mults(7e6, "DL1A", c.lookup("DL1A").unwrap(), None).len(), 2);
        l.add(&c, q(7_010e3, "DL1A", "14"));
        assert!(l.is_dupe(0.0, 7_020e3, "DL1A") && !l.is_dupe(0.0, 14_020e3, "DL1A"));
        l.add(&c, q(7_020e3, "DL1A", "14")); // duplicate
        l.add(&c, q(7_021e3, "JA1A", "25"));
        l.add(&c, q(14_021e3, "DL1A", "14"));
        assert_eq!((l.points, l.mult_count(), l.score()), (5, 6, 30));
        let cab = l.cabrillo("SQ5TK", "");
        assert!(cab.contains("QSO:  7021 CW 2026-12-19 1401 SQ5TK         599 15     JA1A          599 25"), "{cab}");
    }

    #[test]
    fn saves_and_takes_back() {
        let c = Cty::parse(SAMPLE);
        let new = || Log::new(Contest::Ttc, c.lookup("SQ5TK").unwrap().clone());
        let mut l = new();
        for (call, n) in [("DL1A", "1"), ("SP4Z", "2")] {
            l.add(&c, Qso { t: 1_798_572_600.0, freq_hz: 7_020e3, call: call.into(), sent: n.into(), rcvd: "7".into() });
        }
        assert_eq!(l.undo(&c).unwrap().call, "SP4Z");
        assert_eq!((l.qsos.len(), l.points, l.mult_count()), (1, 1, 1));
        let p = std::env::temp_dir().join(format!("contest-companion-{}.jsonl", std::process::id()));
        l.save(&p, "SQ5TK").unwrap();
        let mut m = new();
        m.load(&c, &p).unwrap();
        assert!(std::fs::read_to_string(p.with_extension("cbr")).unwrap().contains("DL1A"));
        std::fs::remove_file(p.with_extension("cbr")).unwrap();
        std::fs::remove_file(&p).unwrap();
        assert!(m.is_dupe(1_798_572_600.0, 7_020e3, "DL1A") && m.score() == 1);
    }

    #[test]
    fn ttc_counts_a_station_again_every_quarter() {
        let c = Cty::parse(SAMPLE);
        let mut l = Log::new(Contest::Ttc, c.lookup("SQ5TK").unwrap().clone());
        let t0 = 1_798_572_600.0; // 2026-12-29 19:30 UTC
        assert_eq!(utc(t0), ("2026-12-29".to_string(), "1930".to_string()));
        let mut add = |min: f64, f: f64, call: &str| {
            let q = Qso { t: t0 + min * 60.0, freq_hz: f, call: call.into(), sent: "1".into(), rcvd: "7".into() };
            let dupe = l.is_dupe(q.t, f, call);
            l.add(&c, q);
            (dupe, l.points, l.mult_count())
        };
        assert_eq!(add(1.0, 7_020e3, "SP4Z"), (false, 1, 1));
        assert_eq!(add(14.0, 7_020e3, "SP4Z"), (true, 1, 1));
        assert_eq!(add(14.5, 3_530e3, "SP4Z"), (false, 2, 1)); // the other band
        assert_eq!(add(15.0, 7_020e3, "SP4Z"), (false, 3, 1)); // the next quarter
        assert_eq!(add(16.0, 7_020e3, "DL1A"), (false, 4, 2));
        assert_eq!(add(17.0, 7_050e3, "DL2A"), (false, 4, 2)); // outside the contest part
    }
}
