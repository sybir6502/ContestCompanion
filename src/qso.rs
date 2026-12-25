//! A contact with a running station, from our first call to its TU: what to
//! send after each of its transmissions. This only proposes; whether it is
//! sent at once or after a key is pressed is up to the operator and to the
//! rules of the contest. `sent` has to be told what was.

use crate::calls::{as_callsign, scp_known};
use crate::copy::{is_report, noise, split_report};
use crate::rules::Field;
use crate::serial::Forecast;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    /// Nothing: it works somebody else, or nothing could be read.
    Nothing,
    /// Our call.
    Call,
    /// 5NN and our exchange.
    Report,
    /// Our call, 5NN and our exchange: it answered us with a wrong call.
    CallReport,
    /// Our exchange alone, twice.
    Exchange,
    /// Ask for its exchange.
    AskExchange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// We have called and wait for an answer.
    Called,
    /// It has answered; we have sent our report.
    Reported,
    /// It has answered, but its exchange was not read; we have asked.
    Asked,
    /// In the log.
    Done,
    /// It says that we have worked before.
    Dupe,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub say: Say,
    /// Clear enough to be sent without the operator looking at it.
    pub sure: bool,
    pub why: &'static str,
}

fn reply(say: Say, sure: bool, why: &'static str) -> Reply {
    Reply { say, sure, why }
}

#[derive(Clone)]
pub struct Qso {
    mycall: String,
    hiscall: String,
    /// What we send, as a number is logged ("28"), and how it is read.
    my_exch: String,
    /// What it sends.
    field: Field,
    /// The zones its country has; empty if anything goes.
    allowed: Vec<String>,
    /// Its exchange as overheard before.
    known: Option<String>,
    /// For serial numbers: what it may send, and the share of characters
    /// read wrong from it.
    numbers: Option<(Forecast, f64)>,
    pub got: Option<String>,
    /// The number to log is only the likeliest one.
    pub doubtful: bool,
    typed: bool,
    pub state: State,
    asked: u32,
}

/// Below this probability a number is asked for again. That takes some 5 s;
/// a wrong number costs a contact and often a multiplier, 25 to 50 s.
const SURE: f64 = 0.9;

/// How much of our call is in what was sent.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
enum Mine {
    No,
    /// One character, or something noise makes too.
    Trace,
    /// About two characters wrong: ours only if it comes with a report.
    Like,
    /// Two characters or more in a row, or three with one wrong.
    Part,
    /// All of it but one character.
    Nearly,
    Whole,
}

/// Edit distance.
fn distance(a: &str, b: &str) -> usize {
    let b = b.as_bytes();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut diag = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let d = (diag + (x != *y) as usize).min(row[j] + 1).min(row[j + 1] + 1);
            diag = std::mem::replace(&mut row[j + 1], d);
        }
    }
    row[b.len()]
}

/// 5NN, also with one element read wrong. Only next to a call, where a
/// report is expected.
fn like_report(t: &str) -> bool {
    (2..=5).contains(&t.len()) && !matches!(t, "AGN" | "CFM" | "NR" | "TEN") && t.contains(['N', 'M', '9']) && as_callsign(t).is_none() && distance(t, "5NN") <= if t.len() > 2 && t.ends_with('N') { 2 } else { 1 }
}

impl Qso {
    pub fn new(mycall: &str, hiscall: &str, my_exch: &str, field: Field, known: Option<String>) -> Qso {
        Qso { mycall: mycall.into(), hiscall: hiscall.into(), my_exch: my_exch.into(), field, allowed: Vec::new(), known, numbers: None, got: None, doubtful: false, typed: false, state: State::Called, asked: 0 }
    }

    /// Only these can be its exchange.
    pub fn allow(mut self, zones: Vec<String>) -> Qso {
        self.allowed = zones;
        self
    }

    /// Check serial numbers against what the station may send now.
    pub fn numbers(mut self, f: Forecast, err: f64) -> Qso {
        self.numbers = Some((f, err));
        self
    }

    /// The number it will send, seen anew: for the next call to it.
    pub fn renumber(&mut self, f: Forecast) {
        if let Some(n) = &mut self.numbers {
            n.0 = f;
        }
    }

    /// The operator has heard it: nothing read changes it any more.
    pub fn type_exchange(&mut self, x: &str) -> bool {
        let Some(x) = self.field.typed(x) else { return false };
        (self.known, self.got) = (Some(x.clone()), Some(x));
        (self.typed, self.doubtful) = (true, false);
        true
    }

    /// How certain the number in `got` is.
    pub fn certainty(&self) -> Option<f64> {
        self.numbers.as_ref().filter(|_| self.got.is_some() && !self.typed).map(|n| n.0.best().1)
    }

    /// What has really been sent, by the program or by the operator.
    pub fn sent(&mut self, say: Say) {
        self.state = match (self.state, say) {
            (State::Done | State::Dupe, _) | (_, Say::Nothing | Say::Call) => self.state,
            (_, Say::Report | Say::CallReport | Say::Exchange) => State::Reported,
            (_, Say::AskExchange) => {
                self.asked += 1;
                State::Asked
            }
        };
    }

    /// How far a word is our call. A question mark does not matter: stations
    /// often leave it out.
    fn mine(&self, w: &str) -> Mine {
        let w = w.trim_matches('?');
        let me = &self.mycall;
        match () {
            _ if w == me => Mine::Whole,
            _ if w.is_empty() || w == self.hiscall => Mine::No,
            _ if me.contains(w) => match w.len() {
                1 => Mine::Trace,
                _ if noise(w) => Mine::Trace,
                n if n + 1 == me.len() => Mine::Nearly,
                _ => Mine::Part,
            },
            _ if w.len() + 1 >= me.len() && w.len() <= me.len() + 1 && distance(w, me) == 1 => Mine::Nearly,
            _ if w.len() >= 3 && w.len() < me.len() && (0..=me.len() - w.len()).any(|i| distance(w, &me[i..i + w.len()]) == 1) => Mine::Part,
            _ if w.len() >= 4 && me.len() >= 5 && distance(w, me) == 2 => Mine::Like,
            _ => Mine::No,
        }
    }

    /// One transmission of the station has ended: what to send now. `words`
    /// are all the words read on its frequency since we stopped sending.
    pub fn over(&mut self, words: &[&str]) -> Reply {
        let toks: Vec<String> = words.iter().flat_map(|w| split_report(w)).collect();
        // Our call and the best trace of it. It may be cut in pieces.
        let mut mine = (Mine::No, 0);
        let mut other: Option<usize> = None;
        let mut doubt = false;
        let mut report = None;
        for i in 0..toks.len() {
            let mut best = self.mine(&toks[i]);
            for n in 2..=4.min(toks.len() - i) {
                let j = toks[i..i + n].concat();
                if j.trim_matches('?') == self.mycall || j == self.hiscall {
                    best = if j == self.hiscall { Mine::No } else { Mine::Whole };
                }
            }
            // Another station's call, not ours read badly.
            // Nor a number: T4N, A1N.
            if let Some(c) = as_callsign(&toks[i]).filter(|_| self.numbers.is_none() || crate::rules::number(&toks[i]).is_none())
                && c != self.mycall
                && c != self.hiscall
                && distance(&c, &self.hiscall) > 1
                && scp_known(&c) != Some(false)
            {
                if best >= Mine::Nearly {
                    doubt |= !self.mycall.contains(&c) && scp_known(&c) == Some(true);
                } else {
                    best = Mine::No;
                    other = Some(i);
                }
            }
            if best > mine.0 {
                mine = (best, i);
            }
            if report.is_none() && is_report(&toks[i], if i > 0 { &toks[i - 1] } else { "" }) {
                report = Some(i);
            }
        }
        // A report read badly, right after our call or another one.
        if report.is_none()
            && let Some(c) = if mine.0 >= Mine::Like { Some(mine.1) } else { other }
        {
            let tail = &toks[c + 1..];
            report = (0..tail.len().min(4)).find_map(|i| {
                let two = tail.get(i + 1).filter(|n| n.len() <= 2 && tail[i].len() <= 2).map(|n| format!("{}{n}", tail[i]));
                if like_report(&tail[i]) && tail[i].len() > 2 {
                    Some(c + 1 + i)
                } else {
                    two.filter(|t| like_report(t)).map(|_| c + 2 + i)
                }
            });
        }
        let has = |l: &[&str]| toks.iter().any(|t| l.contains(&t.as_str()));
        let again = has(&["AGN", "AGN?", "RPT", "RPT?"]);
        let question = toks.iter().any(|t| t.ends_with('?'));
        let ask_nr = has(&["NR?", "NR", "DOK?", "ZONE?", "ZONE", "ITU?", "ITU", "EXCH?", "EXCH"]);
        let ask_call = has(&["CL?", "CL", "CALL?", "CALL"]);
        let ended = has(&["TU", "CFM", "TEST", "CQ", "QRZ", "QRZ?"]) || toks.iter().any(|t| t.len() >= 4 && distance(t, &self.hiscall) <= 1);

        if has(&["B4", "QSOB4", "DUPE"]) && other.is_none() && self.state != State::Done {
            self.state = State::Dupe;
            return reply(Say::Nothing, true, "worked before");
        }
        if let Some(r) = report {
            self.take_exchange(&toks[r + 1..], other.is_some() && mine.0 < Mine::Nearly);
        }
        match self.state {
            State::Done | State::Dupe => reply(Say::Nothing, true, "the contact is over"),
            State::Called => self.answered(mine.0, other, report, doubt, question || again, ended),
            State::Asked => {
                if report.is_none() && (self.got.is_none() || self.doubtful) {
                    self.take_exchange(&toks, false);
                }
                if other.is_some() && mine.0 < Mine::Part {
                    return reply(Say::Nothing, false, "it works somebody else");
                }
                if question && self.got.is_none() {
                    return reply(Say::AskExchange, true, "its exchange is still missing");
                }
                self.report(mine.0)
            }
            State::Reported => {
                let mine_nr = toks.iter().any(|t| t.ends_with('?') && self.my_number(t.trim_matches('?')));
                if ask_call || (!mine_nr && !ask_nr && report.is_none() && toks.iter().any(|t| t.ends_with('?') && t.len() > 2 && (self.mine(t) >= Mine::Part || self.mycall.contains(t.trim_matches('?'))))) {
                    reply(Say::Call, true, "it asks for our call")
                } else if ask_nr || mine_nr {
                    reply(Say::Exchange, true, "it asks for our exchange")
                } else if again || (question && other.is_none() && !ended) {
                    reply(Say::Exchange, true, "it asks for a repeat")
                } else if report.is_some() && mine.0 >= Mine::Nearly && !ended {
                    reply(Say::Report, true, "it has not heard our report")
                } else if ended && mine.0 == Mine::Nearly && !doubt && toks.iter().any(|t| t.len() >= self.mycall.len() && self.mine(t) == Mine::Nearly) {
                    self.state = State::Done;
                    reply(Say::Call, false, "our call may be wrong in its log")
                } else if ended || (other.is_some() && report.is_some()) || toks.iter().any(|t| *t == self.hiscall) {
                    self.state = State::Done;
                    reply(Say::Nothing, true, "confirmed")
                } else if toks.is_empty() {
                    reply(Say::Exchange, false, "nothing heard: did it get our report?")
                } else {
                    reply(Say::Nothing, false, "not understood")
                }
            }
        }
    }

    /// A question about our number: "28?", or a wrong one, "27?". But "5T?"
    /// is a part of SQ5TK.
    fn my_number(&self, t: &str) -> bool {
        let n = |t: &str| crate::rules::number(t);
        t.len() <= 4 && n(t).is_some() && (n(t) == n(&self.my_exch) || (t != "R" && !self.mycall.contains(t)))
    }

    fn answered(&mut self, mine: Mine, other: Option<usize>, report: Option<usize>, doubt: bool, question: bool, ended: bool) -> Reply {
        if report.is_some() && mine >= Mine::Nearly {
            if doubt {
                return reply(Say::CallReport, false, "a call like ours: is it for us?");
            }
            return self.report(mine);
        }
        if other.is_some() && mine < Mine::Nearly {
            return reply(Say::Nothing, true, "it answers somebody else");
        }
        if report.is_some() {
            return if mine >= Mine::Like { reply(Say::CallReport, false, "part of our call with a report") } else { reply(Say::Report, false, "a report, but for whom?") };
        }
        match mine {
            Mine::Whole | Mine::Nearly | Mine::Part => reply(Say::Call, !doubt, "it has part of our call"),
            _ if ended => reply(Say::Call, true, "it calls CQ again"),
            _ if question => reply(Say::Call, true, "it asks who called"),
            Mine::Trace => reply(Say::Call, false, "one character of our call"),
            _ => reply(Say::Nothing, false, "not understood"),
        }
    }

    /// It has answered us: report, or ask for what was not read.
    fn report(&mut self, mine: Mine) -> Reply {
        if (self.got.is_none() || self.doubtful) && self.known.is_none() && self.asked < 2 {
            return reply(Say::AskExchange, true, if self.doubtful { "its number is not certain" } else { "its exchange was not read" });
        }
        if mine == Mine::Nearly {
            reply(Say::CallReport, true, "it answers us, our call not quite right")
        } else {
            reply(Say::Report, true, "it answers us")
        }
    }

    /// A serial number, as far as these words tell it.
    fn take_number(&mut self, toks: &[String], for_other: bool) {
        let Some((f, err)) = &mut self.numbers else { return };
        let stop = |t: &str| matches!(t, "TU" | "CFM" | "TEST" | "CQ" | "QRZ" | "BK" | "K" | "AGN") || t.contains('?') || (as_callsign(t).is_some() && crate::rules::number(t).is_none()) || t == self.hiscall;
        let v: Vec<&str> = toks.iter().map(String::as_str).skip_while(|t| matches!(*t, "NR" | "R") || *t == self.mycall).take_while(|t| !stop(t)).take(6).collect();
        // Something of a number has to be there: none is logged unheard.
        let heard = v.iter().any(|t| *t != "T" && (!noise(t) || crate::rules::number(t).is_some()));
        if heard {
            if self.got.is_some() {
                // Unless we asked, the number read before may have been for
                // somebody else.
                f.maybe_next(if self.state == State::Called { 0.3 } else { 0.02 });
            }
            f.hear(&v, *err, if for_other { 0.1 } else { 0.01 });
        }
        if for_other {
            // The next one will be ours.
            f.pass(23.0);
        } else if heard {
            let (n, p) = f.best();
            self.doubtful = p < SURE;
            self.got = Some(n.to_string());
        }
    }

    fn take_exchange(&mut self, toks: &[String], for_other: bool) {
        if self.typed {
            return;
        }
        if self.numbers.is_some() {
            return self.take_number(toks, for_other);
        }
        if for_other && self.got.is_some() {
            return;
        }
        // The words from the first that can be a part of it on.
        let num = self.field.is_number();
        let can = |t: &str| self.field.parse(t).is_some() || (num && t != "E" && crate::rules::number(t).is_some());
        // "D 23", "D2 3", but not if all of it is there in one piece.
        if !toks.iter().any(|t| self.field.parse(t).is_some())
            && let Some(x) = (0..toks.len()).filter(|&i| self.field.begins(&toks[i])).flat_map(|i| (2..=3).map(move |n| (i, n))).find_map(|(i, n)| self.field.parse(&toks.get(i..i + n)?.concat()))
        {
            self.got = Some(x);
            return;
        }
        let v: Vec<&str> = toks.iter().map(String::as_str).filter(|t| !matches!(*t, "E" | "EE")).skip_while(|t| !can(t)).take_while(|t| can(t)).take(4).collect();
        let ok = |x: &String| self.allowed.is_empty() || self.allowed.contains(x);
        let one = |t: &str| self.field.parse(t).filter(ok);
        // Longer words first: "28 2 8", "2 28"; then pieces, "2 8" but not
        // "8 8", which is 8 sent twice.
        let long = v.iter().filter(|t| t.len() >= 2).find_map(|t| one(t));
        let pieces = || (num && v.len() >= 2 && v[0].len() + v[1].len() <= 4 && (v[0] != v[1] || self.field == Field::Year)).then(|| one(&v[..2].concat())).flatten();
        if let Some(x) = long.or_else(pieces).or_else(|| v.iter().find_map(|t| one(t))) {
            self.got = Some(x);
        }
    }

    /// What to log: what was read, unless it goes against what this station
    /// has been sending to everybody.
    pub fn exchange(&self) -> Option<&str> {
        match (&self.got, &self.known) {
            (_, Some(k)) if self.field != Field::Serial => Some(k),
            (g, k) => g.as_deref().or(k.as_deref()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn county() -> Field {
        let c = crate::cty::Cty::parse(crate::cty::SAMPLE);
        crate::rules::Contest::built_in("ninea").field(c.lookup("SQ5TK").unwrap(), c.lookup("9A1A").unwrap()).unwrap()
    }

    fn qso() -> Qso {
        Qso::new("SQ5TK", "9A5KV", "28", county(), None)
    }

    fn says(q: &mut Qso, text: &str) -> (Say, bool) {
        let r = q.over(&text.split_whitespace().collect::<Vec<_>>());
        q.sent(r.say);
        (r.say, r.sure)
    }

    #[test]
    fn a_plain_contact() {
        let mut q = qso();
        assert_eq!(says(&mut q, "SQ5TK 5NN DU"), (Say::Report, true));
        assert_eq!(says(&mut q, "TU 9A5KV"), (Say::Nothing, true));
        assert_eq!((q.state, q.exchange()), (State::Done, Some("DU")));
    }

    #[test]
    fn part_of_our_call() {
        for t in ["SQ5?", "TK?", "TK", "SQ5", "TK TK", "5TK", "SQ5T", "SQ?", "SQ5TK?", "?", "AGN", "AGN?", "SQ 5 TK", "SQ5 AGN"] {
            assert_eq!(says(&mut qso(), t), (Say::Call, true), "{t}");
        }
        // One character is only a hint, and so is a call that differs in one.
        assert_eq!(says(&mut qso(), "K"), (Say::Call, false));
        assert_eq!(says(&mut qso(), "SQ5TA 5NN DU").0, Say::CallReport);
    }

    #[test]
    fn it_answers_somebody_else() {
        for t in ["DL1ABC 5NN DU", "DL1ABC", "DL3TK 5NN DU", "TK5XX 5NN DU"] {
            assert_eq!(says(&mut qso(), t), (Say::Nothing, true), "{t}");
        }
    }

    #[test]
    fn it_asks_for_our_exchange() {
        for t in ["NR?", "AGN", "AGN?", "?", "NR AGN", "28?", "27?", "28? ITU ITU", "ZONE?"] {
            let mut q = qso();
            says(&mut q, "SQ5TK 5NN DU");
            assert_eq!(says(&mut q, t), (Say::Exchange, true), "{t}");
            assert_eq!(q.state, State::Reported);
            assert_eq!(says(&mut q, "CFM TU"), (Say::Nothing, true));
            assert_eq!(q.state, State::Done);
        }
    }

    #[test]
    fn it_asks_for_our_call_or_misses_the_report() {
        for (t, want) in [("CL?", Say::Call), ("SQ5T?", Say::Call), ("SQ5TK 5NN DU", Say::Report)] {
            let mut q = qso();
            says(&mut q, "SQ5TK 5NN DU");
            assert_eq!(says(&mut q, t), (want, true), "{t}");
        }
    }

    #[test]
    fn asks_for_an_exchange_it_could_not_read() {
        let mut q = qso();
        assert_eq!(says(&mut q, "SQ5TK 5NN E"), (Say::AskExchange, true));
        assert_eq!(says(&mut q, "DU DU"), (Say::Report, true));
        assert_eq!(q.exchange(), Some("DU"));
        // Not when it is known from its other contacts.
        let mut q = Qso::new("SQ5TK", "9A5KV", "28", county(), Some("DU".into()));
        assert_eq!(says(&mut q, "SQ5TK 5NN E"), (Say::Report, true));
    }

    #[test]
    fn reads_a_garbled_report_and_exchange() {
        for (t, x) in [("SQ5TK 5TN 8", "8"), ("SQ5TK 5NN 8 8", "8"), ("SQ5TK 5N N 2 8", "28"), ("SQ5TK HNN 28 EE", "28"), ("SQ5TK 4NN E 28 28", "28"), ("SQ5TK 5NN 2 28", "28")] {
            let mut q = Qso::new("SQ5TK", "W1AW", "28", Field::ItuZone, None);
            assert_eq!(says(&mut q, t), (Say::Report, true), "{t}");
            assert_eq!(q.exchange(), Some(x), "{t}");
        }
        // A zone its country does not have was not read right.
        let mut q = Qso::new("SQ5TK", "W1AW", "28", Field::ItuZone, None).allow(vec!["6".into(), "7".into(), "8".into()]);
        assert_eq!(says(&mut q, "SQ5TK 5NN 28"), (Say::AskExchange, true));
        // The drill found these.
        let mut q = qso();
        says(&mut q, "SQ5TK 5NN DU");
        assert_eq!(says(&mut q, "5T?"), (Say::Call, true));
        assert_eq!(says(&mut q, "SQ5TK EE 5N N DU"), (Say::Report, true));
    }

    #[test]
    fn a_report_without_a_call() {
        assert_eq!(says(&mut qso(), "5NN DU"), (Say::Report, false));
    }

    #[test]
    fn a_hint_the_operator_took() {
        let mut q = qso();
        let r = q.over(&["SQHTA", "5NN", "DU"]);
        assert_eq!((r.say, r.sure, q.state), (Say::CallReport, false, State::Called));
        q.sent(r.say);
        assert_eq!(says(&mut q, "TU 9A5KV TEST"), (Say::Nothing, true));
        assert_eq!(q.state, State::Done);
    }

    #[test]
    fn worked_before() {
        let mut q = qso();
        assert_eq!(says(&mut q, "SQ5TK QSOB4"), (Say::Nothing, true));
        assert_eq!(q.state, State::Dupe);
    }

    #[test]
    fn doks() {
        let got = |text: &str| {
            let mut q = Qso::new("SQ5TK", "DL1A", "17", Field::Dok, None);
            q.over(&text.split(' ').collect::<Vec<_>>());
            q.exchange().map(String::from)
        };
        assert_eq!(got("SQ5TK 5NN D23").as_deref(), Some("D23"));
        assert_eq!(got("SQ5TK 5NN D 23").as_deref(), Some("D23"));
        assert_eq!(got("SQ5TK 5NN DT 1 DT1").as_deref(), Some("D01"));
        assert_eq!(got("SQ5TK 5NN NM NM").as_deref(), Some("NM"));
        assert_eq!(got("SQ5TK 5NN 25SCPO"), None);
        let mut q = Qso::new("SQ5TK", "DL1A", "17", Field::Dok, None);
        assert!(q.type_exchange("25SCPO") && q.exchange() == Some("25SCPO"));
    }

    #[test]
    fn years() {
        let got = |text: &str| {
            let mut q = Qso::new("SQ5TK", "DL1A", "82", Field::Year, None);
            q.over(&text.split(' ').collect::<Vec<_>>());
            q.exchange().map(String::from)
        };
        assert_eq!(got("SQ5TK 5NN 76").as_deref(), Some("76"));
        assert_eq!(got("SQ5TK 5NN T5 T5").as_deref(), Some("05"));
        assert_eq!(got("SQ5TK 5NN 8 8").as_deref(), Some("88"));
        assert_eq!(got("SQ5TK 5NN 7"), None);
    }
}
