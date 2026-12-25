//! Reading contest contacts off the band: who runs on a frequency, who
//! answers, and what each of them sends after the report.
//!
//! A running station repeats its exchange in every contact, so what it will
//! send us can usually be read before we call it.

use crate::cty::{Cty, Place};
use crate::rank::Station;
use crate::rules::{Contest, Field};
use crate::serial::{Forecast, error_rate};
use crate::feed::Word;
use crate::calls::{as_callsign, scp_known, split_glued};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Words this close together belong to one transmission or its answer [s].
const NEAR: f64 = 6.0;
/// A run without its call for this long is over [s].
const RUN_OVER: f64 = 240.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub t: f64,
    pub freq_hz: f64,
    pub call: String,
    pub exch: String,
    /// The same as it was read, and how strong the station was.
    pub raw: String,
    pub snr_db: f32,
    /// Lowest confidence of its characters.
    pub conf: f32,
    /// Sent by the running station (else by one that answered it).
    pub runner: bool,
}

/// What is happening on one channel.
#[derive(Default)]
struct Slot {
    freq_hz: f64,
    snr_db: f32,
    runner: Option<String>,
    /// Calls read right after CQ, TEST, TU or QRZ, not confirmed yet.
    maybe: Option<String>,
    runner_t: f64,
    /// Reports read since the runner last called or sent TU, and when the
    /// last of these was read.
    reports: u32,
    phase_t: f64,
    /// How many times the runner's call was read.
    runner_n: u32,
    /// Words since the runner's own call.
    since_runner: u32,
    /// Call read right before TEST, not confirmed yet.
    before_test: Option<String>,
    /// The last other callsign was read twice in a row.
    twice: bool,
    /// Last other callsign.
    other: Option<(String, f64)>,
    /// Words since the last callsign.
    since_call: u32,
    /// The last callsign was the runner's.
    last_was_runner: bool,
    /// Words since CQ, TEST, TU, QRZ.
    since_cq: u32,
    /// Report read, its exchange not yet: (sender, is it the runner, time).
    report: Option<(String, bool, f64)>,
    /// First pieces of a number sent with gaps in it ("2 8").
    part: String,
    part_conf: f32,
    /// The runner has sent its exchange in this contact, at this time.
    runner_sent: Option<f64>,
    /// Reports since the runner last called: the first is the runner's,
    /// even if it could not be told whom it was for.
    first_report: Option<f64>,
    /// The other station has sent its report as well.
    both: bool,
    /// The words before, the last one at the end.
    prev: [String; 2],
    /// A call sent with gaps between its characters, as far as it is read.
    spelled: String,
    /// Share of words that look like noise, over the last twenty or so.
    noise: f32,
    /// Calls that answered: (call, time).
    callers: Vec<(String, f64)>,
}

impl Slot {
    /// `call` runs on this frequency from now on.
    fn own(&mut self, call: String, t: f64) {
        self.runner = Some(call);
        self.maybe = None;
        self.before_test = None;
        self.runner_t = t;
        self.runner_n = 1;
        (self.reports, self.phase_t) = (0, t);
        self.since_runner = 0;
        self.last_was_runner = true;
        self.runner_sent = None;
        self.first_report = None;
        self.both = false;
        self.other = None;
        self.callers.clear();
    }
}

pub struct Copy<'a> {
    contest: Contest,
    me: Place,
    cty: &'a Cty,
    /// In order, so that equal stations are always ranked alike.
    slots: BTreeMap<u64, Slot>,
    /// Channels in the middle of a number.
    pending: BTreeSet<u64>,
    /// Words come from more than one skimmer.
    pub several: bool,
    /// Exchanges read, by station.
    pub readings: HashMap<String, Vec<Reading>>,
}

/// 5NN and what is usually read for it: N N run together is C, and the
/// dots of the 5 get lost.
const REPORTS: &[&str] = &["5NN", "599", "ENN", "5C", "HNN", "SNN", "5NT", "5NE", "5IN", "TNN", "5N9", "55N", "59N"];

pub fn is_report(w: &str, prev: &str) -> bool {
    REPORTS.contains(&w) || (matches!(w, "NN" | "C") && matches!(prev, "5" | "S" | "H" | "E"))
}

/// Dots and short bursts, as noise and the sidelobes of strong signals are
/// read.
pub fn noise(w: &str) -> bool {
    w.chars().all(|c| matches!(c, 'E' | 'I' | 'S' | 'H' | 'T' | '5' | '?' | '*'))
}
/// Above this share of such words nothing on a channel is believed.
const NOISE_MAX: f32 = 0.45;

/// A callsign, or most of one.
fn callish(w: &str) -> bool {
    w.len() >= 3 && w.chars().any(|c| c.is_ascii_digit()) && w.chars().any(|c| c.is_ascii_alphabetic())
}

/// A piece of a number that may be joined with its neighbour. E alone is
/// more often noise than a 5.
fn piece(w: &str) -> bool {
    w != "E" && w.chars().all(|c| crate::rules::number(&format!("0{c}")).is_some())
}
/// Pieces further apart than this are not one number [s].
const PIECE_GAP: f64 = 1.5;

/// Callsign that can be trusted with one reading.
fn known(call: &str) -> bool {
    scp_known(call) != Some(false)
}

impl<'a> Copy<'a> {
    pub fn new(contest: Contest, me: Place, cty: &'a Cty) -> Copy<'a> {
        Copy { contest, me, cty, slots: BTreeMap::new(), pending: BTreeSet::new(), several: false, readings: HashMap::new() }
    }

    /// Take the next word; exchanges completed by it are returned (and kept).
    pub fn feed(&mut self, w: &Word) -> Vec<Reading> {
        self.feed_split(w, split_report(&w.text))
    }

    /// The same with the word already taken apart, which is the slow part.
    pub fn feed_split(&mut self, w: &Word, toks: impl IntoIterator<Item = String>) -> Vec<Reading> {
        let mut out = Vec::new();
        for tok in toks {
            out.extend(self.number(w, &tok));
            let whole = self.spelled(w.channel, &tok);
            self.token(w, whole.as_deref().unwrap_or(&tok));
            let s = self.slots.entry(w.channel).or_default();
            s.noise += 0.08 * (noise(&tok) as u8 as f32 - s.noise);
            s.prev = [std::mem::take(&mut s.prev[1]), tok];
        }
        self.keep(&out);
        out
    }

    /// "R V 3 ZN" -> RV3ZN: a call in the database, sent with gaps.
    fn spelled(&mut self, id: u64, tok: &str) -> Option<String> {
        let s = self.slots.entry(id).or_default();
        if tok.len() > 3 || !s.part.is_empty() || matches!(tok, "CQ" | "TU") || is_report(tok, &s.prev[1]) {
            s.spelled.clear();
            return None;
        }
        s.spelled += tok;
        let n = s.spelled.len();
        if n > 6 {
            s.spelled.drain(..n - 6);
        }
        if tok.len() == n {
            return None;
        }
        // The longest call the characters end with.
        let call = (0..s.spelled.len().saturating_sub(3)).find_map(|i| {
            let c = as_callsign(s.spelled.get(i..)?)?;
            (scp_known(&c) == Some(true)).then_some(c)
        })?;
        Some(call)
    }

    /// Numbers that nothing was added to for a while are complete.
    pub fn tick(&mut self, now: f64) -> Vec<Reading> {
        let slots = &self.slots;
        self.pending.retain(|id| slots.get(id).is_some_and(|s| !s.part.is_empty()));
        let ids: Vec<u64> = self.pending.iter().copied().collect();
        let out: Vec<Reading> = ids.into_iter().filter_map(|id| self.complete(id, now, false)).collect();
        self.keep(&out);
        out
    }

    fn keep(&mut self, r: &[Reading]) {
        for r in r {
            let v = self.readings.entry(r.call.clone()).or_default();
            // Two skimmers read the same transmission.
            if self.several && v.iter().rev().take(3).any(|x| (x.t - r.t).abs() < 4.0 && x.exch == r.exch && (x.freq_hz - r.freq_hz).abs() < 150.0) {
                continue;
            }
            v.push(r.clone());
        }
    }

    /// Collect the exchange after a report, `tok` being the next word.
    fn number(&mut self, w: &Word, tok: &str) -> Option<Reading> {
        let s = self.slots.get_mut(&w.channel)?;
        let (call, _, t) = s.report.as_ref()?;
        let gap = w.t - t;
        let f = self.cty.lookup(call).and_then(|p| self.contest.field(&self.me, p))?;
        if !f.is_number() {
            // "D 23": the rest of what has begun, or all of it.
            let (old, conf) = (std::mem::take(&mut s.part), s.part_conf);
            let whole = Some(format!("{old}{tok}")).filter(|x| !old.is_empty() && gap < PIECE_GAP && (f.begins(x) || f.parse(x).is_some()));
            s.part_conf = if whole.is_some() { conf.min(w.conf) } else { w.conf };
            s.part = whole.unwrap_or_else(|| tok.to_string());
            if gap < NEAR && f.parse(&s.part).is_some() {
                return self.complete(w.channel, w.t, true);
            }
            if gap < NEAR && f.begins(&s.part) {
                self.pending.insert(w.channel);
                s.report.as_mut()?.2 = w.t;
            } else {
                s.part.clear();
            }
            return None;
        }
        if s.part.is_empty() {
            if gap < NEAR && f.parse(tok).is_some() || (gap < NEAR && tok.len() == 1 && piece(tok)) {
                s.part = tok.to_string();
                self.pending.insert(w.channel);
                s.part_conf = w.conf;
                s.report.as_mut()?.2 = w.t;
            }
            return None;
        }
        let joined = format!("{}{tok}", s.part);
        if gap < PIECE_GAP && piece(&s.part) && piece(tok) && (s.part.len() == 1 || tok.len() == 1) && f.parse(&joined).is_some() {
            s.part = joined;
            s.part_conf = s.part_conf.min(w.conf);
            s.report.as_mut()?.2 = w.t;
            return None;
        }
        self.complete(w.channel, w.t, true)
    }

    fn complete(&mut self, id: u64, now: f64, at_once: bool) -> Option<Reading> {
        let s = self.slots.get_mut(&id)?;
        if !at_once && s.report.as_ref().is_some_and(|r| now - r.2 < PIECE_GAP) {
            return None;
        }
        let part = std::mem::take(&mut s.part);
        let (call, runner, t) = s.report.take()?;
        let f = self.contest.field(&self.me, self.cty.lookup(&call)?)?;
        let exch = f.parse(&part)?;
        if runner {
            s.runner_sent = Some(t);
            s.runner_t = t;
        }
        Some(Reading { t, freq_hz: s.freq_hz, call, exch, raw: part, snr_db: s.snr_db, conf: s.part_conf, runner })
    }

    fn token(&mut self, w: &Word, tok: &str) -> Option<()> {
        let s = self.slots.entry(w.channel).or_default();
        s.freq_hz = w.freq_hz;
        s.snr_db = w.snr_db;
        s.since_call += 1;
        s.since_cq += 1;
        s.since_runner = s.since_runner.saturating_add(1);
        if s.runner.is_some() && w.t - s.runner_t > RUN_OVER {
            *s = Slot { freq_hz: w.freq_hz, snr_db: w.snr_db, since_call: 9, since_cq: 9, ..Slot::default() };
        }
        if matches!(tok, "CQ" | "TEST" | "QRZ" | "QRZ?" | "TU") {
            // It says TU and leaves, as the rules want it. Whoever calls
            // here next is somebody else, or will call CQ again.
            if self.contest.moves_on() && s.both && s.runner.is_some() {
                *s = Slot { freq_hz: w.freq_hz, snr_db: w.snr_db, noise: s.noise, since_call: 9, since_cq: if tok == "TU" { 9 } else { 0 }, prev: std::mem::take(&mut s.prev), ..Slot::default() };
                return None;
            }
            (s.reports, s.phase_t) = (0, w.t);
            // "LZ4A TEST": the call has been sent already, and what comes
            // next is somebody calling LZ4A.
            let called = s.runner.is_some() && s.since_runner <= 2;
            s.since_cq = if called { 9 } else { 0 };
            s.report = None;
            // The same for a station not known yet: its call, twice, right
            // before TEST.
            if tok == "TEST"
                && !called
                && s.since_call <= 1
                && s.noise <= NOISE_MAX
                && let Some((c, _)) = s.other.clone()
            {
                if s.before_test.as_ref() == Some(&c) || (s.runner.is_none() && s.twice) {
                    s.own(c, w.t);
                } else {
                    s.before_test = Some(c);
                }
            }
            if tok != "TU" {
                s.runner_sent = None;
                s.first_report = None;
                s.both = false;
            }
            return None;
        }
        if is_report(tok, &s.prev[1]) {
            s.reports += 1;
            s.phase_t = w.t;
            let runner = s.runner.clone()?;
            // "DL1A 5NN 28": the runner answers DL1A. The next report
            // before the runner calls again is the answer of DL1A.
            let first = s.first_report.is_none_or(|t| w.t - t > 2.5 * NEAR);
            // "5 NN" is two words.
            let two = !REPORTS.contains(&tok);
            let before = &s.prev[if two { 0 } else { 1 }];
            let answered = s.since_call <= 1 + two as u32 && !s.last_was_runner;
            let repeated = s.runner_sent.is_some_and(|t| w.t - t < 1.0) && answered;
            s.report = if s.noise > NOISE_MAX {
                None
            } else if first || repeated {
                (answered || (callish(before) && *before != runner)).then_some((runner, true, w.t))
            } else {
                s.other.as_ref().map(|(c, _)| (c.clone(), false, w.t))
            };
            if first {
                s.first_report = Some(w.t);
            }
            s.both = !first && (s.both || !repeated);
            return None;
        }
        if s.report.is_some() && !s.part.is_empty() {
            return None;
        }
        let call = as_callsign(tok)?;
        if self.cty.lookup(&call).is_none() {
            return None;
        }
        // Only the first call after CQ or TEST is the caller's own.
        let after_cq = s.since_cq <= 2;
        s.since_cq = 9;
        s.since_call = 0;
        s.report = None;
        if s.runner.as_ref() == Some(&call) {
            s.runner_sent = None;
            s.first_report = None;
            s.both = false;
            s.runner_t = w.t;
            s.runner_n += 1;
            (s.reports, s.phase_t) = (0, w.t);
            s.since_runner = 0;
            s.maybe = None;
            s.before_test = None;
            s.last_was_runner = true;
            return None;
        }
        s.last_was_runner = false;
        // A5KV after 9A5KV on the same frequency: the same call, cut off.
        if s.noise > NOISE_MAX || s.runner.as_ref().is_some_and(|r| r.len() > call.len() && r.contains(&call)) {
            return None;
        }
        if after_cq {
            // A new owner of the frequency: at once if the call is in the
            // database and nobody runs here, else at the second reading.
            if s.maybe.as_ref() == Some(&call) || (s.runner.is_none() && known(&call)) {
                s.own(call, w.t);
            } else {
                s.maybe = Some(call);
            }
            return None;
        }
        if known(&call) {
            if s.runner.is_some() && !s.callers.iter().any(|c| c.0 == call) {
                s.callers.push((call.clone(), w.t));
            }
            s.twice = s.other.as_ref().is_some_and(|(c, t)| *c == call && w.t - t < NEAR);
            s.other = Some((call, w.t));
        }
        None
    }

    /// The exchange of `call` as the running station sent it, if the
    /// readings agree well enough: at least two, weighted by confidence.
    pub fn majority(&self, call: &str) -> Option<String> {
        let r: Vec<&Reading> = self.readings.get(call)?.iter().filter(|r| r.runner).collect();
        let mut n: HashMap<&str, (usize, f32)> = HashMap::new();
        for x in &r {
            let e = n.entry(&x.exch).or_default();
            e.0 += 1;
            e.1 += x.conf * x.conf;
        }
        let total: f32 = n.values().map(|e| e.1).sum();
        let (best, (k, w)) = n.into_iter().max_by(|a, b| a.1.1.total_cmp(&b.1.1).then_with(|| a.0.cmp(b.0)))?;
        (k >= 2 && w >= 0.66 * total).then(|| best.to_string())
    }

    /// The exchange to expect of `call`. A single reading counts when the
    /// country file says the same.
    pub fn exchange(&self, call: &str) -> Option<String> {
        if self.cty.lookup(call).and_then(|p| self.contest.field(&self.me, p)) == Some(Field::Serial) {
            return None; // another one every time: see `forecast`
        }
        self.majority(call).or_else(|| {
            let g = self.contest.guess(&self.me, call, self.cty.lookup(call)?)?;
            self.readings.get(call)?.iter().any(|r| r.exch == g).then_some(g)
        })
    }

    /// What number `call` may send to us at `now`.
    pub fn forecast(&self, call: &str, now: f64) -> Forecast {
        let mut f = Forecast::new(self.contest.minutes(now));
        let mut last: Option<f64> = None;
        let all: Vec<&Reading> = self.readings.get(call).into_iter().flatten().filter(|r| r.runner).collect();
        // Old ones add little, and the list shows forecasts all the time.
        let skip = if f.wide() { all.len().saturating_sub(8) } else { 0 };
        for r in &all[skip..] {
            if let Some(t) = last {
                f.pass(r.t - t);
            }
            f.hear(&[&r.raw], error_rate(r.snr_db), 0.06);
            last = Some(r.t);
        }
        if let Some(t) = last {
            f.pass(now - t);
        }
        f
    }

    /// The exchange to show before a call: as overheard, or the number that
    /// comes next, "~47".
    pub fn expects(&self, call: &str, now: f64) -> Option<String> {
        let serial = self.contest.field(&self.me, self.cty.lookup(call)?) == Some(Field::Serial);
        if !serial {
            return self.exchange(call);
        }
        self.readings.get(call)?.iter().any(|r| r.runner).then(|| format!("~{}", self.forecast(call, now).best().0))
    }

    /// Stations running now.
    pub fn stations(&self, now: f64) -> Vec<Station> {
        let mut v: Vec<Station> = self
            .slots
            .iter()
            .filter_map(|(id, s)| {
                let call = s.runner.clone().filter(|_| s.noise <= NOISE_MAX)?;
                (now - s.runner_t < RUN_OVER).then(|| Station {
                    exch: self.exchange(&call),
                    call,
                    freq_hz: s.freq_hz,
                    channel: *id,
                    snr_db: s.snr_db,
                    last_heard: s.runner_t,
                    times: s.runner_n,
                    reports: s.reports,
                    phase_t: s.phase_t,
                    callers: s.callers.iter().filter(|c| now - c.1 < 15.0).count() as u32,
                })
            })
            .collect();
        // The same station on two channels: the stronger one.
        v.sort_by(|a, b| b.snr_db.total_cmp(&a.snr_db));
        let mut seen = std::collections::HashSet::new();
        v.retain(|s| seen.insert(s.call.clone()));
        // A5KV on the frequency of 9A5KV is the same station, cut off.
        let all: Vec<(String, f64)> = v.iter().map(|s| (s.call.clone(), s.freq_hz)).collect();
        v.retain(|s| !all.iter().any(|(c, f)| c.len() > s.call.len() && c.contains(&s.call) && (f - s.freq_hz).abs() < 100.0));
        v
    }
}

/// Take a run-together word apart: "DL1A5NN28" -> DL1A 5NN 28.
pub fn split_report(w: &str) -> Vec<String> {
    split_glued(w)
        .into_iter()
        .flat_map(|w| {
            for r in ["5NN", "599", "ENN", "5C"] {
                if let Some(rest) = w.strip_prefix(r)
                    && !rest.is_empty()
                    && as_callsign(&w).is_none()
                {
                    return vec![r.to_string(), rest.to_string()];
                }
            }
            vec![w]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cty::SAMPLE;

    fn run(contest: Contest, text: &str) -> Vec<(String, String, bool)> {
        let cty = Cty::parse(SAMPLE);
        let mut c = Copy::new(contest, cty.lookup("SQ5TK").unwrap().clone(), &cty);
        let mut out = Vec::new();
        // "_" is a pause of one word.
        for (i, w) in text.split(' ').enumerate().filter(|w| w.1 != "_") {
            let w = Word { t: 1000.0 + i as f64 * 0.8, channel: 1, freq_hz: 7_020e3, snr_db: 20.0, conf: 1.0, text: w.into(), late: 1.0 };
            out.extend(c.feed(&w));
        }
        out.extend(c.tick(1e9));
        let out = out.into_iter().map(|r| (r.call, r.exch, r.runner)).collect();
        out
    }

    fn r(call: &str, exch: &str, runner: bool) -> (String, String, bool) {
        (call.into(), exch.into(), runner)
    }

    #[test]
    fn both_sides_of_a_contact() {
        assert_eq!(
            run(Contest::built_in("ninea"), "CQ TEST DL1A DL1A SP4Z SP4Z 5NN 28 R 5NN 28 TU DL1A JA1A JA1A 5NN 28 5NN 45 TU"),
            [r("DL1A", "28", true), r("SP4Z", "28", false), r("DL1A", "28", true), r("JA1A", "45", false)]
        );
    }

    #[test]
    fn croatian_county_and_glued_words() {
        assert_eq!(run(Contest::built_in("ninea"), "TEST 9A1A 9A1A DL1A DL1A5NNZG 5NN28"), [r("9A1A", "ZG", true), r("DL1A", "28", false)]);
    }

    #[test]
    fn as_the_decoder_really_reads_them() {
        // From the recording of 2026-12-19: 5NN read as 5C, gaps in 28.
        assert_eq!(run(Contest::built_in("ninea"), "TEST DL1A SP4Z 5C28 5 NN 2 8 E E TU DL1A"), [r("DL1A", "28", true), r("SP4Z", "28", false)]);
        assert_eq!(run(Contest::built_in("ninea"), "TU DL1A TEST JA1AX* 5NN 28 _ _ _ TU DL1A"), [r("DL1A", "28", true)]);
        assert_eq!(run(Contest::built_in("ninea"), "TEST DL1A SP4Z 5NN U D TU"), [r("DL1A", "28", true)]);
        assert_eq!(run(Contest::built_in("ttc"), "TEST TTC DL1A TEST DL1A SP4Z ENN T A N TU"), [r("DL1A", "19", true)]);
        // Noise after a number is not part of it.
        assert_eq!(run(Contest::built_in("ttc"), "TEST TTC DL1A TEST DL1A SP4Z 5NN 4 6 E TU"), [r("DL1A", "46", true)]);
    }

    #[test]
    fn the_call_before_test_owns_the_frequency() {
        // LZ4A sends "LZ4A LZ4A TEST"; DL1A and JA1A call it, twice each.
        assert_eq!(
            run(Contest::built_in("ninea"), "SP4Z SP4Z TEST DL1A DL1A 5NN 28 TU SP4Z SP4Z TEST JA1A JA1A 5NN 28 _ TU SP4Z TEST"),
            [r("SP4Z", "28", true), r("SP4Z", "28", true)]
        );
    }

    #[test]
    fn number_to_expect() {
        let cty = Cty::parse(SAMPLE);
        let mut c = Copy::new(Contest::built_in("ttc"), cty.lookup("SQ5TK").unwrap().clone(), &cty);
        // 1945 UTC; the 7 of T47 is read as 8.
        let start = 86400.0 * 20_000.0 + 19.75 * 3600.0;
        let text = "TEST DL1A DL1A SP4Z 5NN T45 5NN T12 TU DL1A TEST _ _ _ _ _ _ _ _ _ _ _ JA1A 5NN T46 5NN TT3 TU DL1A TEST _ _ _ _ _ _ _ _ _ _ _ 9A1A 5NN T48 5NN T21 TU DL1A TEST";
        for (i, w) in text.split(' ').enumerate().filter(|w| w.1 != "_") {
            c.feed(&Word { t: start + i as f64, channel: 1, freq_hz: 7_020e3, snr_db: 20.0, conf: 1.0, text: w.into(), late: 1.0 });
        }
        assert_eq!(c.expects("SP4Z", start + 60.0), None);
        let e = c.expects("DL1A", start + 60.0).unwrap();
        assert!(e == "~48" || e == "~49", "{e}");
    }

    #[test]
    fn no_guess_without_a_runner() {
        assert_eq!(run(Contest::built_in("ninea"), "SP4Z 5NN 28 TU"), []);
    }

    #[test]
    fn doks_and_moving_on() {
        let r = |c: &str, e: &str, k| (c.to_string(), e.to_string(), k);
        assert_eq!(run(Contest::built_in("xmas"), "TEST DL1A SP4Z 5NN D23 SP4Z 5NN T17 TU"), [r("DL1A", "D23", true), r("SP4Z", "17", false)]);
        assert_eq!(run(Contest::built_in("xmas"), "TEST DL1A SP4Z 5NND23 5NN T17 TU"), [r("DL1A", "D23", true), r("SP4Z", "17", false)]);
        assert_eq!(run(Contest::built_in("xmas"), "TEST DL1A SP4Z 5NN D 2 3 5NN 17 TU"), [r("DL1A", "D23", true), r("SP4Z", "17", false)]);
        assert_eq!(run(Contest::built_in("xmas"), "TEST SP4Z DL1A 5NN 17 R 5NN NM TU"), [r("SP4Z", "17", true), r("DL1A", "NM", false)]);
        // It has to leave after the contact, but not in other contests.
        let cty = Cty::parse(SAMPLE);
        let left = |contest, text: &str| {
            let mut c = Copy::new(contest, cty.lookup("SQ5TK").unwrap().clone(), &cty);
            for (i, t) in text.split(' ').enumerate() {
                c.feed(&Word { t: i as f64, channel: 1, freq_hz: 7e6, snr_db: 30.0, conf: 0.9, text: t.into(), late: 0.0 });
            }
            c.stations(20.0).into_iter().map(|s| s.call).collect::<Vec<_>>()
        };
        let one = "TEST DL1A SP4Z 5NN D23 TU 5NN T17 TU";
        assert_eq!(left(Contest::built_in("xmas"), "TEST DL1A SP4Z 5NN D23 TU 5NN T17"), ["DL1A"]);
        assert!(left(Contest::built_in("xmas"), one).is_empty());
        assert_eq!(left(Contest::built_in("ttc"), one), ["DL1A"]);
        // The other one takes the frequency.
        assert_eq!(left(Contest::built_in("xmas"), &format!("{one} TEST SP4Z SP4Z")), ["SP4Z"]);
    }
}
