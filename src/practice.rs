//! Practising on a recording: the stations are those of the recording until
//! we call one; from then on it is made up (see `drill`) and answers us.

use crate::drill::{EARS, Ear, Over, Rng, Station, sent};
use crate::calls::scp_all;
use crate::copy::{is_report, split_report};
use crate::feed::Word;
use crate::qso::Say;
use crate::rules::number;
use crate::serial::length;
use crate::sound::Cmd;
use std::collections::VecDeque;
use std::sync::mpsc;

/// The decoder hands a word out this long after its end [s].
const DELAY: f64 = 1.5;

struct Fake {
    station: Station<'static>,
    freq_hz: f64,
    snr_db: f32,
    ear: Ear,
    wpm: f64,
    /// It has us in its log.
    confirmed: bool,
    /// Its last words to us, and when it does something without us.
    last: String,
    repeats: u32,
    alone: Option<f64>,
}

/// Numbers sent on one frequency (channels come and go), where a contest without them was recorded.
struct Counter {
    freq_hz: f64,
    n: u32,
    runner: bool,
    after_report: bool,
    /// The number is replaced; more pieces of the old one may follow.
    dropping: bool,
}

pub struct Practice {
    r: Rng,
    others: Vec<&'static str>,
    fake: Option<Fake>,
    /// What is heard now: call, frequency.
    tuned: Option<(String, f64)>,
    queue: VecDeque<Word>,
    sound: Option<mpsc::Sender<Cmd>>,
    counters: Option<Vec<Counter>>,
}

impl Practice {
    pub fn new(seed: u64, numbers: bool, sound: Option<mpsc::Sender<Cmd>>) -> Practice {
        let others = scp_all().into_iter().filter(|c| (4..=6).contains(&c.len()) && !c.contains('/')).collect();
        Practice { r: Rng(seed), others, fake: None, tuned: None, queue: VecDeque::new(), sound, counters: numbers.then(Vec::new) }
    }

    fn sound(&self, c: Cmd) {
        if let Some(s) = &self.sound {
            let _ = s.send(c);
        }
    }

    /// The operator listens to this station (call, frequency, is it being
    /// worked), or to none.
    pub fn listen(&mut self, to: Option<(&str, f64, bool)>, now: f64) {
        let over = self.fake.as_ref().is_some_and(|f| !to.is_some_and(|t| t.2 && t.0 == f.station.call));
        if over {
            self.fake = None;
            self.queue.clear();
        }
        let same = match (&self.tuned, &to) {
            (Some(a), Some(b)) => a.0 == b.0 && (a.1 - b.1).abs() < 100.0,
            (None, None) => true,
            _ => false,
        };
        if over || !same {
            self.tuned = to.map(|t| (t.0.to_string(), t.1));
            self.sound(Cmd::Tune(to.map(|t| (t.1, now))));
        }
    }

    /// Our first call: from now on the station is made up. `exch` is what
    /// it is likely to send; `serial`: a number, another in every contact.
    #[allow(clippy::too_many_arguments)]
    fn make(&mut self, me: &str, call: &str, freq_hz: f64, snr_db: f32, exch: Option<String>, my_exch: &str, serial: bool) {
        let exch = exch.unwrap_or_else(|| if serial { (5 + self.r.below(120)).to_string() } else { self.r.pick(&["ZG", "DU", "ST", "VZ", "OS", "SB"]).to_string() });
        let pad = |x: &str| if serial { format!("{x:0>3}") } else { x.to_string() };
        let mut others: Vec<&'static str> = Vec::new();
        if !self.others.is_empty() {
            others = (0..6).map(|_| self.r.pick(&self.others)).collect();
            let end = me.get(me.len().saturating_sub(2)..).unwrap_or(me);
            let start = self.r.below(self.others.len());
            others.extend(self.others.iter().cycle().skip(start).take(4000).filter(|c| c.ends_with(end)).take(3));
            others.retain(|c| *c != me && *c != call);
        }
        if others.is_empty() {
            others.push("DL1ABC");
        }
        // A few short strings per contact, only when practising.
        let station = Station { me: me.to_string().leak(), call: call.to_string().leak(), exch: pad(&exch), my_exch: pad(my_exch), rival: None, others: others.leak(), has_us: false, serial };
        let ear = EARS[if snr_db > 25.0 { 1 } else if snr_db > 12.0 { 2 } else { 3 }];
        let wpm = 25.0 + 7.0 * self.r.next();
        self.fake = Some(Fake { station, freq_hz, snr_db, ear, wpm, confirmed: false, last: String::new(), repeats: 0, alone: None });
        self.sound(Cmd::MadeUp(snr_db));
    }

    /// We send this, from `now` to `until`.
    #[allow(clippy::too_many_arguments)]
    pub fn sent(&mut self, say: Say, text: &str, wpm: f64, now: f64, until: f64, contact: impl FnOnce() -> Option<Partner>) {
        if self.fake.is_none() {
            let Some(p) = contact() else { return };
            self.make(&p.me, &p.call, p.freq_hz, p.snr_db, p.exch, &p.my_exch, p.serial);
        }
        self.sound(Cmd::Send { text: text.into(), wpm, ours: true, after: 0.0 });
        let Some(f) = &mut self.fake else { return };
        if f.confirmed {
            return;
        }
        f.repeats = 0;
        // Now and then nobody hears us.
        if !f.station.has_us && self.r.chance(0.12) {
            f.alone = Some(until + 7.0);
            return;
        }
        let o: Over = f.station.after(say, &mut self.r);
        f.last = o.text.clone();
        f.confirmed = o.kind == "confirms" || o.kind == "worked before";
        let to_other = matches!(o.kind, "answers somebody else" | "two callers, takes the other");
        let at = until + 0.3 + 0.5 * self.r.next();
        let end = self.transmit(&o.text, at, now);
        let Some(f) = &mut self.fake else { return };
        if to_other {
            // The other station's report, then it is free again.
            f.station.rival = None;
            f.station.next_number();
            f.last = String::new();
            f.alone = Some(end + 4.0);
        } else {
            f.alone = (!f.confirmed).then_some(end + 8.0);
        }
    }

    /// The station sends `text` at `at`: to the loudspeaker and, through a
    /// decoder that errs, to the program. Returns when it ends.
    fn transmit(&mut self, text: &str, at: f64, now: f64) -> f64 {
        let Some(f) = &self.fake else { return at };
        let (wpm, ear, freq_hz, snr_db) = (f.wpm, f.ear, f.freq_hz, f.snr_db);
        self.sound(Cmd::Send { text: text.into(), wpm, ours: false, after: at - now });
        let long = length(text) as f64 * 1.2 / wpm;
        let words = ear.hear(text, &mut self.r);
        let total: usize = words.iter().map(|w| length(w) + 6).sum::<usize>().max(1);
        let mut done = 0;
        for w in words {
            done += length(&w) + 6;
            let t = at + long * done as f64 / total as f64 + DELAY;
            self.queue.push_back(Word { t, channel: u64::MAX, freq_hz, snr_db, conf: 0.95, text: w, late: DELAY });
        }
        at + long
    }

    /// Words that are due now.
    pub fn poll(&mut self, now: f64) -> Vec<Word> {
        if let Some(f) = &mut self.fake
            && f.alone.is_some_and(|t| now >= t)
        {
            let text = if f.station.has_us && f.repeats < 2 && !f.last.is_empty() {
                f.repeats += 1;
                f.last.clone()
            } else {
                f.station.has_us = false;
                format!("TU {0} TEST {0}", f.station.call)
            };
            let end = self.transmit(&text, now, now);
            if let Some(f) = &mut self.fake {
                f.alone = Some(end + 8.0);
            }
        }
        let n = self.queue.iter().take_while(|w| w.t <= now).count();
        self.queue.drain(..n).collect()
    }

    /// Put serial numbers in place of the zones that were sent.
    pub fn renumber(&mut self, w: Word) -> Vec<Word> {
        let Some(all) = &mut self.counters else { return vec![w] };
        let r = &mut self.r;
        let i = all.iter().position(|c| (c.freq_hz - w.freq_hz).abs() < 100.0).unwrap_or(all.len());
        if i == all.len() {
            all.push(Counter { freq_hz: w.freq_hz, n: 5 + r.below(90) as u32, runner: true, after_report: false, dropping: false });
        }
        let c = &mut all[i];
        let mut out = Vec::new();
        let mut prev = String::new();
        for t in split_report(&w.text) {
            let digits = number(&t).is_some();
            let text = if matches!(t.as_str(), "TU" | "TEST" | "CQ") {
                if !c.runner {
                    c.n += 1;
                }
                (c.runner, c.after_report, c.dropping) = (true, false, false);
                t.clone()
            } else if is_report(&t, &prev) {
                (c.after_report, c.dropping) = (true, false);
                t.clone()
            } else if c.after_report && digits {
                (c.after_report, c.dropping) = (false, true);
                let n = if std::mem::take(&mut c.runner) { c.n } else { 1 + r.below(120) as u32 };
                sent(&format!("{n:03}"), r)
            } else if c.dropping && digits && t.len() <= 2 {
                continue;
            } else {
                c.dropping = false;
                t.clone()
            };
            prev = t;
            out.push(Word { text, ..w.clone() });
        }
        out
    }
}

/// Whom we call, for the first call.
pub struct Partner {
    pub me: String,
    pub call: String,
    pub freq_hz: f64,
    pub snr_db: f32,
    pub exch: Option<String>,
    pub my_exch: String,
    pub serial: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str) -> Word {
        Word { t: 0.0, channel: 3, freq_hz: 7e6, snr_db: 30.0, conf: 1.0, text: text.into(), late: 0.5 }
    }

    #[test]
    fn tunes_only_when_it_has_to() {
        let (tx, rx) = mpsc::channel();
        let mut p = Practice::new(1, false, Some(tx));
        let mut tunes = |to, now| {
            p.listen(to, now);
            rx.try_iter().filter(|c| matches!(c, Cmd::Tune(_))).count()
        };
        assert_eq!(tunes(Some(("DL1A", 7_020e3, false)), 1.0), 1);
        assert_eq!(tunes(Some(("DL1A", 7_020.04e3, false)), 2.0), 0); // drift
        assert_eq!(tunes(Some(("DL1A", 7_020e3, true)), 3.0), 0); // picked
        assert_eq!(tunes(Some(("SP4Z", 7_025e3, false)), 4.0), 1);
        assert_eq!(tunes(None, 5.0), 1);
    }

    #[test]
    fn zones_become_numbers() {
        let mut p = Practice::new(1, true, None);
        let mut own = Vec::new();
        for w in "TEST SP4Z DL1A 5NN 28 5NN 2 8 TU SP4Z JA1A 5NN28 5NN 45 TU SP4Z".split(' ') {
            own.extend(p.renumber(word(w)).into_iter().map(|w| w.text));
        }
        let n: Vec<u32> = own.iter().zip(&own[1..]).filter(|x| x.0 == "5NN").map(|x| number(x.1).unwrap()).collect();
        assert_eq!(n.len(), 4, "{own:?}");
        assert_eq!(n[2], n[0] + 1);
        assert!(!own.contains(&"8".to_string()));
        // Left alone where it is what the contest wants.
        assert_eq!(Practice::new(1, false, None).renumber(word("5NN28"))[0].text, "5NN28");
    }

    #[test]
    fn a_station_that_answers() {
        // Calls and reports until it confirms, many times over.
        let mut confirmed = 0;
        for seed in 0..200 {
            let mut p = Practice::new(seed, false, None);
            let mut now = 100.0;
            for k in 0..10 {
                let say = if p.fake.as_ref().is_some_and(|f| f.station.has_us) { Say::Report } else { Say::Call };
                let partner = || Some(Partner { me: "SQ5TK".into(), call: "SP4Z".into(), freq_hz: 7e6, snr_db: 30.0, exch: Some("47".into()), my_exch: "1".into(), serial: true });
                p.sent(say, "SQ5TK", 28.0, now, now + 2.0, partner);
                assert!(k > 0 || p.poll(now + 2.0).is_empty(), "words before they were sent");
                now += 25.0;
                p.poll(now);
                if p.fake.as_ref().unwrap().confirmed {
                    confirmed += 1;
                    break;
                }
            }
        }
        assert!(confirmed > 190, "{confirmed}");
    }
}
