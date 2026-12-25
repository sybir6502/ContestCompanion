//! A made-up running station to try the replies of `qso` on. It copies us
//! badly now and then and asks back the way stations in the recording of
//! 2026-12-19 did; what it sends goes through a decoder that garbles as much
//! as the real one. The shares of what happens are assumed, not measured.

use crate::calls::scp_all;
use crate::qso::{Qso, Say, State};
use crate::report::Setup;
use crate::rules::{Contest, Field};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;
use std::io::Write;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn chance(&mut self, p: f64) -> bool {
        self.next() < p
    }
    fn below(&mut self, n: usize) -> usize {
        ((self.next() * n as f64) as usize).min(n - 1)
    }
    fn pick<'a, T: ?Sized>(&mut self, v: &[&'a T]) -> &'a T {
        v[self.below(v.len())]
    }
}

const MORSE: &[(char, &str)] = &[
    ('A', ".-"), ('B', "-..."), ('C', "-.-."), ('D', "-.."), ('E', "."), ('F', "..-."), ('G', "--."), ('H', "...."),
    ('I', ".."), ('J', ".---"), ('K', "-.-"), ('L', ".-.."), ('M', "--"), ('N', "-."), ('O', "---"), ('P', ".--."),
    ('Q', "--.-"), ('R', ".-."), ('S', "..."), ('T', "-"), ('U', "..-"), ('V', "...-"), ('W', ".--"), ('X', "-..-"),
    ('Y', "-.--"), ('Z', "--.."), ('0', "-----"), ('1', ".----"), ('2', "..---"), ('3', "...--"), ('4', "....-"),
    ('5', "....."), ('6', "-...."), ('7', "--..."), ('8', "---.."), ('9', "----."), ('?', "..--.."),
];

/// Reception as measured on the recording: how often a call in the middle of
/// a contact was read whole, cut in two, or wrong.
#[derive(Clone, Copy)]
struct Ear {
    name: &'static str,
    /// Per character, per word, and stray characters per word.
    wrong: f64,
    cut: f64,
    stray: f64,
}

const EARS: [Ear; 4] = [
    Ear { name: "perfect", wrong: 0.0, cut: 0.0, stray: 0.0 },
    Ear { name: "strong (over 25 dB)", wrong: 0.022, cut: 0.05, stray: 0.05 },
    Ear { name: "medium (12-25 dB)", wrong: 0.065, cut: 0.07, stray: 0.12 },
    Ear { name: "weak", wrong: 0.21, cut: 0.08, stray: 0.3 },
];

impl Ear {
    fn hear(&self, text: &str, r: &mut Rng) -> Vec<String> {
        let mut out = Vec::new();
        for w in text.split_whitespace() {
            let mut s = String::new();
            for c in w.chars() {
                match MORSE.iter().find(|m| m.0 == c) {
                    Some((_, code)) if r.chance(self.wrong) => s += &garble(code, r),
                    _ => s.push(c),
                }
            }
            if s.len() > 1 && r.chance(self.cut) {
                let i = 1 + r.below(s.len() - 1);
                let b = s.split_off(i);
                out.push(std::mem::replace(&mut s, b));
            }
            if !s.is_empty() {
                out.push(s);
            }
            if r.chance(self.stray) {
                out.push(r.pick(&["E", "E", "I", "T", "S", "EE"]).to_string());
            }
        }
        out
    }
}

/// One element lost, stretched, or taken for the end of the character.
fn garble(code: &str, r: &mut Rng) -> String {
    let find = |c: &str| MORSE.iter().find(|m| m.1 == c).map(|m| m.0);
    for _ in 0..5 {
        let i = r.below(code.len());
        let (a, b) = (&code[..i], &code[i + 1..]);
        let got: Option<String> = match r.below(3) {
            0 if code.len() == 1 => Some(String::new()),
            0 => find(&format!("{a}{b}")).map(String::from),
            1 => find(&format!("{a}{}{b}", if &code[i..i + 1] == "." { "-" } else { "." })).map(String::from),
            _ if i > 0 => find(a).zip(find(&code[i..])).map(|(x, y)| format!("{x}{y}")),
            _ => None,
        };
        if let Some(g) = got {
            return g;
        }
    }
    "*".into()
}

/// What the station has just sent, and which replies to it are right.
struct Over {
    kind: &'static str,
    text: String,
    right: &'static [Say],
}

/// A number the way it is sent, often with cut digits.
fn sent(exch: &str, r: &mut Rng) -> String {
    let cut = r.chance(0.5);
    exch.chars()
        .map(|c| match c {
            '0' if cut => 'T',
            '9' if cut => 'N',
            '1' if cut && r.chance(0.3) => 'A',
            c => c,
        })
        .collect()
}

struct Station<'a> {
    me: &'a str,
    call: &'a str,
    exch: String,
    my_exch: String,
    /// Another station calling at the same time, whose call shares a part
    /// with ours.
    rival: Option<&'a str>,
    others: &'a [&'a str],
    /// It has read our call.
    has_us: bool,
}

const ANSWER: &[Say] = &[Say::Report, Say::CallReport, Say::AskExchange];

impl Station<'_> {
    fn answer(&mut self, kind: &'static str, r: &mut Rng) -> Over {
        self.has_us = true;
        let x = sent(&self.exch, r);
        let x = if r.chance(0.15) { format!("{x} {x}") } else { x };
        let twice = if r.chance(0.1) { format!("{} ", self.me) } else { String::new() };
        Over { kind, text: format!("{twice}{} 5NN {x}", self.me), right: ANSWER }
    }

    fn part(&self, r: &mut Rng) -> String {
        let n = 2 + r.below(self.me.len() - 2);
        let i = [0, 0, self.me.len() - n, r.below(self.me.len() - n + 1)][r.below(4)];
        self.me[i..i + n].to_string()
    }

    /// After our call.
    fn called(&mut self, r: &mut Rng) -> Over {
        if let Some(o) = self.rival.take() {
            return if r.chance(0.5) {
                self.answer("two callers, takes us", r)
            } else {
                Over { kind: "two callers, takes the other", text: format!("{o} 5NN {}", sent(&self.exch, r)), right: &[Say::Nothing] }
            };
        }
        let u = r.next();
        let q = if r.chance(0.35) { "?" } else { "" };
        match u {
            _ if u < 0.52 => self.answer("answers us", r),
            _ if u < 0.69 => {
                let p = self.part(r);
                let text = if r.chance(0.3) { format!("{p}{q} {p}{q}") } else if r.chance(0.1) { format!("{p} AGN") } else { format!("{p}{q}") };
                Over { kind: if q.is_empty() { "part of our call, no ?" } else { "part of our call with ?" }, text, right: &[Say::Call] }
            }
            _ if u < 0.73 => {
                let i = r.below(self.me.len());
                let c = MORSE.iter().find(|m| self.me[i..].starts_with(m.0)).map_or(String::new(), |m| garble(m.1, r));
                let text = format!("{}{c}{} 5NN {}", &self.me[..i], &self.me[i + 1..], sent(&self.exch, r));
                self.has_us = true;
                Over { kind: "our call wrong, with a report", text, right: &[Say::CallReport, Say::Call, Say::AskExchange] }
            }
            _ if u < 0.82 => Over { kind: "answers somebody else", text: format!("{} 5NN {}", r.pick(self.others), sent(&self.exch, r)), right: &[Say::Nothing] },
            _ if u < 0.88 => Over { kind: "? or AGN", text: r.pick(&["?", "? ?", "AGN", "AGN AGN", "AGN?", "QRZ?"]).into(), right: &[Say::Call] },
            _ if u < 0.94 => {
                let p = self.part(r);
                self.rival = self.others.iter().copied().filter(|c| c.contains(&p)).nth(r.below(3));
                Over { kind: "part shared by two callers", text: format!("{p}{q}"), right: &[Say::Call] }
            }
            _ if u < 0.98 => {
                let text = r.pick(&["CQ TEST # #", "TEST # #", "# # TEST", "CQ # TEST"]).replace('#', self.call);
                Over { kind: "calls CQ again", text, right: &[Say::Call] }
            }
            _ => Over { kind: "worked before", text: format!("{} {}", self.me, r.pick(&["QSOB4", "B4", "QSO B4"])), right: &[Say::Nothing] },
        }
    }

    /// After our report.
    fn reported(&mut self, r: &mut Rng) -> Over {
        let u = r.next();
        let x = sent(&self.my_exch, r);
        match u {
            _ if u < 0.78 => {
                let text = r.pick(&["TU", "TU #", "TU # TEST", "CFM TU", "R TU CQ TEST # #", "TU CQ #", "R TU"]).replace('#', self.call);
                Over { kind: "confirms", text, right: &[Say::Nothing] }
            }
            _ if u < 0.84 => Over { kind: "our exchange: AGN, ?", text: r.pick(&["AGN", "AGN AGN", "AGN?", "?", "AGN E"]).into(), right: &[Say::Exchange, Say::Report] },
            _ if u < 0.89 => Over { kind: "our exchange: NR?", text: r.pick(&["NR?", "NR", "NR AGN", "NR? NR?"]).into(), right: &[Say::Exchange, Say::Report] },
            _ if u < 0.92 => Over { kind: "our exchange: 28?", text: format!("{x}?"), right: &[Say::Exchange, Say::Report] },
            _ if u < 0.96 => {
                let p = self.part(r);
                Over { kind: "our call: CL?, SQ5?", text: if r.chance(0.5) { "CL?".into() } else { format!("{p}?") }, right: &[Say::Call, Say::CallReport] }
            }
            _ => {
                let o = self.answer("has not heard our report", r);
                Over { right: &[Say::Report, Say::CallReport], ..o }
            }
        }
    }
}

#[derive(Default)]
struct Score {
    /// Right and sure, wrong and sure, right hint, wrong hint.
    n: [u32; 4],
}

/// Real transmissions instead of made-up ones: "MYCALL HISCALL words..." in
/// every line, all of them answers with a report.
pub fn replay(su: &Setup, file: &std::path::Path, show: usize, out: &mut dyn Write) -> Result<()> {
    let me = su.cty.lookup(&su.mycall).with_context(|| format!("{}: country unknown", su.mycall))?;
    let mut n: BTreeMap<String, u32> = BTreeMap::new();
    let (mut all, mut shown) = (0, 0);
    for l in std::fs::read_to_string(file)?.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        let [mycall, call, text @ ..] = &w[..] else { continue };
        let Some(field) = su.cty.lookup(call).and_then(|p| su.contest.field(me, p)) else { continue };
        let a = Qso::new(mycall, call, "28", field, None).over(text);
        all += 1;
        *n.entry(format!("{:?}, {}", a.say, if a.sure { "sure" } else { "hint" })).or_default() += 1;
        if !ANSWER.contains(&a.say) && shown < show {
            shown += 1;
            writeln!(out, "  {l}: {:?}, {}", a.say, a.why)?;
        }
    }
    for (k, n) in n {
        writeln!(out, "{k:<24}{n:5}  {:.1}%", 100.0 * n as f64 / all as f64)?;
    }
    Ok(())
}

pub fn drill(su: &Setup, contacts: u32, any_call: bool, show: usize, out: &mut dyn Write) -> Result<()> {
    let me = su.cty.lookup(&su.mycall).with_context(|| format!("{}: country unknown", su.mycall))?;
    let scp: Vec<&str> = scp_all().into_iter().filter(|c| (4..=6).contains(&c.len()) && !c.contains('/')).collect();
    ensure!(!scp.is_empty(), "the drill needs MASTER.SCP (--scp)");
    for ear in EARS {
        let mut r = Rng(1);
        let mut by: BTreeMap<&'static str, Score> = BTreeMap::new();
        // Contacts by how they ended.
        let mut ends: BTreeMap<&'static str, u32> = BTreeMap::new();
        let (mut overs, mut sends, mut shown) = (0u32, 0u32, 0);
        for k in 0..contacts {
            let mycall = if any_call { r.pick(&scp) } else { &su.mycall };
            // The station: with an exchange that can be known.
            let (call, field, exch) = loop {
                let c = r.pick(&scp);
                let Some(p) = su.cty.lookup(c) else { continue };
                let Some(f) = su.contest.field(me, p) else { continue };
                let x = match f {
                    Field::Serial => (1 + r.below(400)).to_string(),
                    Field::County => r.pick(&["ZG", "DU", "ST", "VZ", "OS", "SB"]).to_string(),
                    Field::State => r.pick(&["MA", "NY", "ON", "FL", "TX"]).to_string(),
                    _ => su.contest.guess(p).unwrap_or_default(),
                };
                if c != mycall {
                    break (c, f, x);
                }
            };
            let pad = |x: &str| if su.contest == Contest::Ttc { format!("{x:0>3}") } else { x.to_string() };
            let my_exch = if field == Field::Serial { (1 + k % 150).to_string() } else { su.contest.guess(me).unwrap_or("15".into()) };
            // Others that call: some of them share a part of our call.
            let mut others: Vec<&str> = (0..6).map(|_| r.pick(&scp)).collect();
            let start = r.below(scp.len());
            let end = &mycall[mycall.len() - 2..];
            others.extend(scp.iter().cycle().skip(start).take(4000).filter(|c| c.ends_with(end)).take(3));
            others.retain(|c| *c != mycall && *c != call);
            let known = (field != Field::Serial && r.chance(0.6)).then(|| exch.clone());
            let mut s = Station { me: mycall, call, exch: pad(&exch), my_exch: pad(&my_exch), rival: None, others: &others, has_us: false };
            let zones: Vec<String> = match (field, su.cty.lookup(call)) {
                (Field::CqZone, Some(p)) => su.cty.zones(p).iter().map(|z| z.0.to_string()).collect(),
                (Field::ItuZone, Some(p)) => su.cty.zones(p).iter().map(|z| z.1.to_string()).collect(),
                _ => Vec::new(),
            };
            let mut q = Qso::new(mycall, call, &my_exch, field, known).allow(zones);
            let mut last = Say::Call;
            let mut confirmed = false; // it has us in its log
            let mut lost = 0;
            let mut end = "not finished";
            for _ in 0..12 {
                let mut o = match last {
                    _ if confirmed => Over { kind: "goes on without us", text: format!("CQ TEST {call} {call}"), right: &[Say::Nothing] },
                    Say::Report | Say::CallReport | Say::Exchange if s.has_us => s.reported(&mut r),
                    Say::AskExchange if s.has_us => {
                        let x = sent(&s.exch, &mut r);
                        Over { kind: "its exchange again", text: format!("{x} {x}"), right: &[Say::Report, Say::CallReport, Say::AskExchange] }
                    }
                    // It waited for our report.
                    _ if s.has_us => s.answer("answers us again", &mut r),
                    _ => s.called(&mut r),
                };
                if o.kind == "our call: CL?, SQ5?" && !confirmed {
                    s.has_us = true;
                }
                confirmed |= o.kind == "confirms";
                let heard = ear.hear(&o.text, &mut r);
                let w: Vec<&str> = heard.iter().map(String::as_str).collect();
                let before = q.state;
                let a = q.over(&w);
                overs += 1;
                // Our log closed too early: the next over tells.
                if o.kind == "worked before" && q.state != State::Dupe {
                    o.right = &[Say::Nothing, Say::Call];
                }
                let right = o.right.contains(&a.say);
                by.entry(o.kind).or_default().n[match (right, a.sure) {
                    (true, true) => 0,
                    (false, true) => 1,
                    (true, false) => 2,
                    (false, false) => 3,
                }] += 1;
                if !right && a.sure && shown < show {
                    shown += 1;
                    writeln!(out, "  {mycall} calls {call}, {before:?}; {}: {:?} read as {:?}: {:?}, {}", o.kind, o.text, w.join(" "), a.say, a.why)?;
                }
                if a.sure && a.say != Say::Nothing {
                    sends += 1;
                }
                // A hint is taken as given; the operator would often do better.
                last = a.say;
                q.sent(a.say);
                if o.kind == "worked before" {
                    end = "worked before";
                    break;
                }
                if confirmed && (q.state == State::Done || o.kind == "goes on without us") {
                    end = match (q.state == State::Done, q.exchange()) {
                        (true, Some(x)) if x == exch => "logged right",
                        (true, Some(_)) => "logged with a wrong exchange",
                        (true, None) => "logged without an exchange",
                        _ => "confirmed, but not noticed",
                    };
                    break;
                }
                if q.state == State::Done {
                    end = "closed too early";
                    break;
                }
                if matches!(o.kind, "answers somebody else" | "two callers, takes the other") {
                    // Its contact goes first, then we call again.
                    last = Say::Call;
                    s.rival = None;
                }
                lost = if a.say == Say::Nothing && o.right[0] != Say::Nothing { lost + 1 } else { 0 };
                if lost == 3 {
                    end = "station gave up";
                    break;
                }
            }
            *ends.entry(end).or_default() += 1;
        }
        let sum = by.values().fold([0; 4], |a: [u32; 4], s| std::array::from_fn(|i| a[i] + s.n[i]));
        let pc = |n: u32, of: u32| 100.0 * n as f64 / of.max(1) as f64;
        writeln!(out, "\nReception: {}. {contacts} contacts, {overs} overs, {sends} replies sent without asking", ear.name)?;
        let line = |out: &mut dyn Write, name: &str, n: &[u32; 4]| {
            let all = n.iter().sum::<u32>();
            writeln!(out, "  {name:<32}{all:7}  right {:5.1}%  WRONG {:4.1}%  | hint right {:4.1}%  hint wrong {:4.1}%", pc(n[0], all), pc(n[1], all), pc(n[2], all), pc(n[3], all))
        };
        for (k, s) in &by {
            line(out, k, &s.n)?;
        }
        line(out, "ALL", &sum)?;
        let e: Vec<String> = ends.iter().map(|(k, n)| format!("{k} {:.1}%", pc(*n, contacts))).collect();
        writeln!(out, "  Contacts: {}", e.join(", "))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbles_as_much_as_asked() {
        let mut r = Rng(7);
        let whole = |e: &Ear, r: &mut Rng| (0..4000).filter(|_| e.hear("9A5KV", r).first().is_some_and(|w| w == "9A5KV")).count() as f64 / 4000.0;
        // Measured: 84%, 66% and 26% of the calls were read whole.
        for (e, want) in EARS.iter().zip([1.0, 0.84, 0.66, 0.26]) {
            let got = whole(e, &mut r);
            assert!((got - want).abs() < 0.04, "{}: {got}", e.name);
        }
    }
}
