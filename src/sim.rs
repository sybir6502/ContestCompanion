//! Taking part in a recorded contest, on paper. The recording says when
//! each running station listened, whom it answered and what the decoder read
//! of it. Whether it would have heard us is not in it: that is drawn, for
//! several assumed strengths of our signal.
//!
//! The program chooses with what it had heard until then, and hears nothing
//! while it transmits. The rest of the band does not react to us: a station
//! that answers us instead of somebody else goes on as recorded.

use crate::feed::{Event, Word};
use crate::report::Setup;
use crate::{calls, copy, cty, log, rank};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::Path;

pub struct Plan {
    pub tries: u32,
    pub pause: f64,
    /// Give up after this much silence, and after this long in all [s].
    pub quiet: f64,
    pub wait: f64,
    pub runs: u64,
    pub log: bool,
    /// Write every station believed to run, and whether it did, here.
    pub stations: Option<std::path::PathBuf>,
}

/// A running station has just called and listens.
#[derive(Clone, Debug, PartialEq)]
struct Opening {
    t: f64,
    freq_hz: f64,
    /// It answered somebody before it called again.
    answered: bool,
    /// Its next call [s], if it came.
    next: Option<f64>,
    /// The exchange the decoder read from it in that contact.
    read: Option<String>,
}

/// What the recording knows: the stations that really ran, and when.
struct World {
    stations: HashMap<String, Vec<Opening>>,
    truth: HashMap<String, String>,
    /// When something was sent, by frequency in steps of BIN.
    active: HashMap<i64, Vec<f64>>,
    start: f64,
    end: f64,
}

/// Seconds. From the end of the last contact to being ready on another
/// frequency.
const MOVE: f64 = 4.0;
/// Our call, about 28 wpm.
const CALL: f64 = 2.5;
/// Our report and exchange.
const REPORT: f64 = 3.0;
/// From a station's call to the end of our part of the contact, where the
/// recording does not say how long this one took.
const CONTACT: f64 = 18.0;
/// Asking for a repeat and getting it.
const AGAIN: f64 = 6.0;
/// From the end of a word to when the skimmer hands it out (median).
const DELAY: f64 = 1.5;
/// A station that has not called for this long is not there.
const SILENT: f64 = 40.0;
/// A station more than this off the expected frequency is another one [Hz].
const SAME_HZ: f64 = 150.0;

const BIN: f64 = 50.0;
fn bin(hz: f64) -> i64 {
    (hz / BIN).floor() as i64
}

/// Spots by call: (time, frequency in Hz). Only calls two skimmers agree on.
fn load_rbn(path: &Path) -> Result<HashMap<String, Vec<(f64, f64)>>> {
    let text = std::fs::read(path).with_context(|| path.display().to_string())?;
    let mut by: HashMap<String, (HashSet<String>, Vec<(f64, f64)>)> = HashMap::new();
    for l in String::from_utf8_lossy(&text).lines() {
        // "1797688861.4<TAB>DX de OL7M-#:  7012.3  LZ4A  CW ..."
        let Some((t, rest)) = l.split_once('\t') else { continue };
        let w: Vec<&str> = rest.trim_start_matches("DX de ").split_whitespace().collect();
        if let (Ok(t), [who, f, call, "CW", ..]) = (t.parse::<f64>(), &w[..])
            && let Ok(khz) = f.parse::<f64>()
        {
            let e = by.entry(call.to_string()).or_default();
            e.0.insert(who.to_string());
            e.1.push((t, khz * 1e3));
        }
    }
    Ok(by.into_iter().filter(|(_, v)| v.0.len() >= 2).map(|(c, v)| (c, v.1)).collect())
}

/// One token on the band, with the time it ended.
struct Tok {
    end: f64,
    freq_hz: f64,
    text: String,
}

/// When `call` listened, from what was read on its frequency. Its call is
/// looked for in the text without spaces, because words get run together.
fn openings(call: &str, near: &[&Tok]) -> Vec<Opening> {
    // Its calls: index of the token each of them ends in.
    let mut text = String::new();
    let mut tok_of = Vec::new();
    for (i, x) in near.iter().enumerate() {
        text += &x.text;
        tok_of.resize(text.len(), i);
    }
    let mut at: Vec<usize> = text.match_indices(call).map(|(k, _)| tok_of[k + call.len() - 1]).collect();
    at.dedup();
    let mut v: Vec<Opening> = Vec::new();
    let mut calls = at.into_iter().peekable();
    // Reports since it last called. After TU it listens, with or without its
    // call.
    let mut reports = 0;
    let mut started = false;
    let mut by_tu = false;
    for (i, x) in near.iter().enumerate() {
        let named = calls.next_if_eq(&i).is_some();
        started |= named;
        if !started {
            continue;
        }
        let report = i > 0 && copy::is_report(&x.text, &near[i - 1].text);
        reports += report as u32;
        if !(named || x.text == "TU" && reports > 0) {
            // "9A1A TEST": it listens after TEST.
            if matches!(x.text.as_str(), "TEST" | "CQ")
                && let Some(o) = v.last_mut()
                && reports == 0
                && x.end - o.t < 2.5
            {
                o.t = x.end;
            }
            continue;
        }
        if let Some(o) = v.last_mut() {
            // The call sent twice, or "TU 9A1A".
            if x.end - o.t < if by_tu { 8.0 } else { 4.0 } && reports == 0 {
                o.t = x.end;
                by_tu = false;
                continue;
            }
            o.answered = reports > 0;
            o.next = Some(x.end);
        }
        reports = 0;
        by_tu = !named;
        v.push(Opening { t: x.end, freq_hz: x.freq_hz, answered: false, next: None, read: None });
    }
    v
}

impl World {
    fn new(words: &[Word], rbn: &HashMap<String, Vec<(f64, f64)>>, su: &Setup, me: &cty::Place) -> World {
        let mut toks = Vec::new();
        for w in words {
            for text in copy::split_report(&w.text) {
                toks.push(Tok { end: w.t - DELAY, freq_hz: w.freq_hz, text });
            }
        }
        toks.sort_by(|a, b| a.end.total_cmp(&b.end));
        let mut bins: HashMap<i64, Vec<usize>> = HashMap::new();
        for (i, k) in toks.iter().enumerate() {
            bins.entry(bin(k.freq_hz)).or_default().push(i);
        }
        // Where and when RBN heard each station call CQ, in one entry per
        // frequency.
        let mut own: BTreeMap<&String, Vec<(f64, f64, f64)>> = BTreeMap::new();
        for (c, spots) in rbn {
            let mut v: Vec<(f64, f64, f64)> = Vec::new();
            for &(t, f) in spots {
                match v.iter_mut().find(|r| (r.0 - f).abs() < SAME_HZ) {
                    Some(r) => (r.1, r.2) = (r.1.min(t), r.2.max(t)),
                    None => v.push((f, t, t)),
                }
            }
            own.insert(c, v);
        }
        // Everything read, to know what was sent.
        let mut all = copy::Copy::new(su.contest, me.clone(), &su.cty);
        for w in words {
            all.tick(w.t);
            all.feed(w);
        }
        all.tick(f64::MAX);
        let mut truth = HashMap::new();
        let mut stations = HashMap::new();
        for (call, places) in own {
            let read: Vec<&copy::Reading> = all.readings.get(call).into_iter().flatten().filter(|r| r.runner).collect();
            let mut n: BTreeMap<&str, usize> = BTreeMap::new();
            read.iter().for_each(|r| *n.entry(&r.exch).or_default() += 1);
            let best = n.iter().max_by_key(|e| *e.1).filter(|e| *e.1 >= 3 && *e.1 * 10 >= read.len() * 6).map(|e| e.0.to_string());
            if let Some(g) = best.or_else(|| su.contest.guess(&su.me, call, su.cty.lookup(call)?)) {
                truth.insert(call.clone(), g);
            }
            let mut v: Vec<Opening> = Vec::new();
            for (f, t0, t1) in places {
                let mut near: Vec<&Tok> = (bin(f - SAME_HZ)..=bin(f + SAME_HZ))
                    .filter_map(|b| bins.get(&b))
                    .flatten()
                    .map(|&j| &toks[j])
                    .filter(|x| (x.freq_hz - f).abs() < SAME_HZ && x.end > t0 - 600.0 && x.end < t1 + 600.0)
                    .collect();
                near.sort_by(|a, b| a.end.total_cmp(&b.end));
                let mut o = openings(call, &near);
                for x in &mut o {
                    x.read = read.iter().find(|r| r.t > x.t && x.answered && x.next.is_some_and(|n| r.t <= n)).map(|r| r.exch.clone());
                }
                v.extend(o);
            }
            v.sort_by(|a, b| a.t.total_cmp(&b.t));
            // Two spotted frequencies closer than the ear can tell.
            v.dedup_by(|b, a| b.t - a.t < 1.0 && (b.freq_hz - a.freq_hz).abs() < 2.0 * SAME_HZ);
            if v.len() >= 3 {
                stations.insert(call.clone(), v);
            }
        }
        let (start, end) = (words.first().map_or(0.0, |w| w.t), words.last().map_or(0.0, |w| w.t));
        let mut active: HashMap<i64, Vec<f64>> = HashMap::new();
        for k in toks.iter().filter(|k| k.text.len() >= 2 && !copy::noise(&k.text)) {
            active.entry(bin(k.freq_hz)).or_default().push(k.end);
        }
        World { stations, truth, active, start, end }
    }

    /// When an operator who came to `freq_hz` at `t` gives up: after
    /// `quiet` seconds without a signal, or `long` seconds in all.
    fn leaves(&self, freq_hz: f64, t: f64, quiet: f64, long: f64) -> f64 {
        let mut v: Vec<f64> = (bin(freq_hz - 75.0)..=bin(freq_hz + 75.0))
            .filter_map(|b| self.active.get(&b))
            .flat_map(|v| v[v.partition_point(|x| *x <= t)..].iter().copied().take_while(|x| *x < t + long))
            .collect();
        v.sort_by(f64::total_cmp);
        let mut last = t;
        for x in v {
            if x - last > quiet {
                break;
            }
            last = x;
        }
        (last + quiet).min(t + long)
    }

    /// What the decoder makes of the exchange, the n-th time it is sent
    /// from `t` on: as it was in the station's contacts from then on.
    fn reading(&self, call: &str, t: f64, n: usize) -> Option<String> {
        let v = self.stations.get(call)?;
        let i = v.partition_point(|o| o.t < t);
        v[i..].iter().chain(v[..i].iter().rev()).filter(|o| o.answered).nth(n)?.read.clone()
    }
}

/// How well we are heard.
#[derive(Clone, Copy)]
struct Reach {
    name: &'static str,
    /// Chance that a station nobody else calls answers us, at 20 dB here.
    base: f64,
    /// How much of our strength there shows in theirs here.
    by_snr: f64,
}

const REACH: [Reach; 4] = [
    Reach { name: "weak", base: 0.3, by_snr: 1.0 },
    Reach { name: "medium", base: 0.6, by_snr: 1.0 },
    Reach { name: "good", base: 0.85, by_snr: 1.0 },
    // The ranking counts on loud stations hearing us better. If they do not:
    Reach { name: "medium, any SNR", base: 0.6, by_snr: 0.0 },
];
const WAYS: [&str; 3] = ["ranking", "loudest", "sweep"];

/// Random number 0..1 that depends on nothing but its arguments, so that
/// luck is the same for every way of choosing.
fn luck(seed: u64, call: &str, k: u64) -> f64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for b in call.bytes().chain(k.to_le_bytes()) {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((h ^ (h >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

impl Reach {
    fn chance(&self, seed: u64, call: &str, snr_db: f64, others: bool) -> f64 {
        let u = luck(seed, call, u64::MAX).clamp(0.001, 0.999);
        // Paths differ: the same station is good or bad for us all along.
        let path = 0.6 * (u / (1.0 - u)).ln();
        let x = (self.base / (1.0 - self.base)).ln() + self.by_snr * ((snr_db - 20.0) / 7.0).clamp(-2.5, 2.5) + path;
        let p = 1.0 / (1.0 + (-x).exp());
        // Somebody else was answered: that one was at least as good there
        // about half of the time.
        if others { 0.5 * p } else { p }
    }
}

#[derive(Default, Clone)]
struct Tally {
    calls: u32,
    qsos: u32,
    /// Contacts that count after checking, and their points x multipliers.
    good: u32,
    points: u32,
    mults: u32,
    score: u32,
    wrong_exch: u32,
    /// Exchange asked for again, exchange logged from earlier readings.
    again: u32,
    prefilled: u32,
    /// Calls that turned out not to be a station running there.
    not_there: u32,
    /// Seconds: moving, waiting for the station to listen, in contacts, in
    /// calls that were not answered, with nobody to call.
    time: [f64; 5],
    /// Contacts in every quarter of an hour.
    quarters: Vec<u32>,
    lines: Vec<String>,
}

const STAGES: [&str; 5] = ["moving", "waiting", "contacts", "unanswered", "nobody"];

struct Sim<'a> {
    world: &'a World,
    su: &'a Setup,
    me: &'a cty::Place,
    plan: &'a Plan,
    way: &'static str,
    reach: Reach,
    seed: u64,
}

impl Sim<'_> {
    fn choose(&self, list: Vec<rank::Choice>, freq_hz: f64) -> Option<rank::Choice> {
        match self.way {
            "loudest" => list.into_iter().max_by(|a, b| a.station.snr_db.total_cmp(&b.station.snr_db)),
            "sweep" => {
                let up = |c: &rank::Choice| {
                    let d = c.station.freq_hz - freq_hz;
                    if d > 0.0 { d } else { d + 1e6 }
                };
                list.into_iter().min_by(|a, b| up(a).total_cmp(&up(b)))
            }
            _ => list.into_iter().next(),
        }
    }

    fn run(&self, words: &[Word], split: &[Vec<String>]) -> Tally {
        let (w, su) = (self.world, self.su);
        let mut heard = copy::Copy::new(su.contest, self.me.clone(), &su.cty);
        // What the program believes, and what stands after checking.
        let mut log = log::Log::new(su.contest, self.me.clone());
        let mut checked = log::Log::new(su.contest, self.me.clone());
        let mut y = Tally { quarters: vec![0; ((w.end - w.start) / 900.0).ceil() as usize], ..Tally::default() };
        let (mut i, mut t, mut freq_hz) = (0, w.start, 0.0);
        let mut failed: HashMap<String, f64> = HashMap::new();
        let mut sending: Vec<(f64, f64)> = Vec::new();
        while t < w.end {
            while i < words.len() && words[i].t <= t {
                let x = &words[i];
                let end = x.t - DELAY;
                heard.tick(x.t);
                if !sending.iter().any(|s| end > s.0 && end < s.1 + 0.5) {
                    heard.feed_split(x, split[i].iter().cloned());
                }
                i += 1;
            }
            sending.retain(|s| s.1 > t - 10.0);
            heard.tick(t);
            let o = rank::Outlook { goal_points: su.goal_points, goal_mults: su.goal_mults, done: (t - w.start) / (w.end - w.start) };
            let mut list = rank::rank(&heard.stations(t), &log, &su.cty, &o, t);
            list.retain(|c| failed.get(&c.station.call).is_none_or(|f| t - f > self.plan.pause));
            let Some(c) = self.choose(list, freq_hz) else {
                t += 1.0;
                y.time[4] += 1.0;
                continue;
            };
            let call = c.station.call.clone();
            if (c.station.freq_hz - freq_hz).abs() > 50.0 {
                t += MOVE;
                y.time[0] += MOVE;
            }
            freq_hz = c.station.freq_hz;
            let mut done = false;
            for _ in 0..self.plan.tries {
                let leave = w.leaves(freq_hz, t, self.plan.quiet, self.plan.wait);
                let open = w.stations.get(&call).and_then(|v| {
                    v[v.partition_point(|o| o.t < t)..].iter().find(|o| (o.freq_hz - freq_hz).abs() < SAME_HZ)
                });
                let Some(op) = open.filter(|o| o.t < leave) else {
                    y.not_there += 1;
                    if self.plan.log {
                        let v = w.stations.get(&call);
                        let why = match v {
                            None => "not a station RBN confirms".to_string(),
                            Some(v) => {
                                let last = v.iter().rev().find(|o| o.t < t);
                                let next = v.iter().find(|o| o.t >= t);
                                let d = |o: Option<&Opening>| o.map_or("never".into(), |o| format!("{:+.0} s at {:.2}", o.t - t, o.freq_hz / 1e3));
                                format!("called {}, then {}", d(last), d(next))
                            }
                        };
                        y.lines.push(format!("{} {:8.2} {call:<10} not there: last heard {:.0} s ago; {why}", log::utc_hms(t), freq_hz / 1e3, t - c.station.last_heard));
                    }
                    y.time[1] += leave - t;
                    t = leave;
                    break;
                };
                y.time[1] += op.t - t;
                y.calls += 1;
                sending.push((op.t, op.t + CALL));
                let p = self.reach.chance(self.seed, &call, c.station.snr_db as f64, op.answered);
                if luck(self.seed, &call, op.t.to_bits()) >= p {
                    // Not us. The station calls again after the other contact.
                    t = op.next.map_or(op.t + 10.0, |n| n.min(op.t + SILENT)).max(op.t + CALL);
                    y.time[3] += t - op.t;
                    continue;
                }
                let mut end = op.t + op.next.filter(|_| op.answered).map_or(CONTACT, |n| (n - 4.0 - op.t).clamp(12.0, 30.0));
                // The exchange: read now, known from before, or asked for.
                let known = heard.exchange(&call);
                // A zone its country does not have is a misreading.
                let place = su.cty.lookup(&call);
                let allowed = place.map(|p| su.contest.allowed(&su.me, &su.cty, &call, p)).unwrap_or_default();
                let ok = |r: &String| allowed.is_empty() || allowed.contains(r);
                let mut got = w.reading(&call, op.t, 0).filter(ok);
                let mut n = 0;
                while n < 2 && (got.is_none() && known.is_none() || n == 0 && got.is_some() && known.is_some() && got != known) {
                    n += 1;
                    end += AGAIN;
                    let r = w.reading(&call, op.t, n).filter(ok);
                    got = if r.is_some() && r != got && got.is_some() { known.clone() } else { r.or(got) };
                }
                y.again += n as u32;
                y.prefilled += got.is_none() as u32;
                let rcvd = got.or(known).or_else(|| su.contest.guess(&su.me, &call, su.cty.lookup(&call)?)).unwrap_or_default();
                sending.push((end - 1.0 - REPORT, end - 1.0));
                y.time[2] += end - op.t;
                t = end;
                done = true;
                if t > w.end {
                    break;
                }
                let right = w.truth.get(&call).is_none_or(|x| *x == rcvd);
                y.qsos += 1;
                y.wrong_exch += !right as u32;
                y.quarters[((op.t - w.start) / 900.0) as usize] += 1;
                if self.plan.log {
                    y.lines.push(format!(
                        "{} {:8.2} {call:<10} {rcvd:<3}{} {:3.0} dB {} pt {}",
                        log::utc_hms(op.t),
                        freq_hz / 1e3,
                        if right { " " } else { "!" },
                        c.station.snr_db,
                        c.points,
                        c.new_mults.join(", ")
                    ));
                }
                let q = log::Qso { t, freq_hz, call: call.clone(), sent: String::new(), rcvd };
                if right {
                    y.good += 1;
                    checked.add(&su.cty, q.clone());
                }
                log.add(&su.cty, q);
                break;
            }
            if !done {
                failed.insert(call, t);
            }
        }
        (y.points, y.mults, y.score) = (checked.points, checked.mult_count(), checked.score());
        y
    }
}

pub fn simulate(events: impl Iterator<Item = Result<Event>>, rbn: &Path, su: &Setup, plan: &Plan, out: &mut dyn Write) -> Result<()> {
    let me = su.cty.lookup(&su.mycall).with_context(|| format!("{}: country unknown", su.mycall))?.clone();
    let mut words = Vec::new();
    for e in events {
        if let Event::Word(w) = e? {
            words.push(w);
        }
    }
    words.sort_by(|a, b| a.t.total_cmp(&b.t));
    let world = World::new(&words, &load_rbn(rbn)?, su, &me);
    let open: usize = world.stations.values().map(Vec::len).sum();
    let busy = world.stations.values().flatten().filter(|o| o.answered).count();
    writeln!(
        out,
        "{} - {} UTC, {} running stations confirmed by RBN, they listened {open} times and answered {busy} times",
        log::utc_hms(world.start),
        log::utc_hms(world.end),
        world.stations.len()
    )?;

    if let Some(p) = &plan.stations {
        let mut f = std::io::BufWriter::new(std::fs::File::create(p)?);
        let mut heard = copy::Copy::new(su.contest, me.clone(), &su.cty);
        let mut next = world.start + 60.0;
        for w in &words {
            heard.tick(w.t);
            heard.feed(w);
            if w.t >= next {
                next += 7.0;
                for s in heard.stations(w.t) {
                    // Time to its next listening after we could be there.
                    let wait = world
                        .stations
                        .get(&s.call)
                        .and_then(|v| v.iter().find(|o| o.t > w.t + MOVE && (o.freq_hz - s.freq_hz).abs() < SAME_HZ))
                        .map_or(999.0, |o| (o.t - w.t).min(999.0));
                    let scp = calls::scp_known(&s.call) == Some(true);
                    writeln!(
                        f,
                        "{:.0} {} {} {} {:.0} {:.1} {} {} {:.1} {wait:.1}",
                        w.t - world.start, s.call, s.times, scp as u8, s.snr_db, w.t - s.last_heard, s.callers, s.reports.min(3), w.t - s.phase_t
                    )?;
                }
            }
        }
    }

    let split: Vec<Vec<String>> = words.iter().map(|w| copy::split_report(&w.text)).collect();
    let jobs: Vec<Sim> = REACH
        .iter()
        .flat_map(|r| WAYS.iter().map(move |w| (*r, *w)))
        .flat_map(|(reach, way)| (0..plan.runs).map(move |seed| (reach, way, seed)))
        .map(|(reach, way, seed)| Sim { world: &world, su, me: &me, plan, way, reach, seed })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut res: Vec<(usize, Tally)> = std::thread::scope(|s| {
        let n = std::thread::available_parallelism().map_or(1, |n| n.get());
        let h: Vec<_> = (0..n)
            .map(|_| {
                s.spawn(|| {
                    let mut v = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(j) = jobs.get(i) else { return v };
                        v.push((i, j.run(&words, &split)));
                    }
                })
            })
            .collect();
        h.into_iter().flat_map(|h| h.join().expect("a run failed")).collect()
    });
    res.sort_by_key(|r| r.0);

    let hours = (world.end - world.start) / 3600.0;
    for (k, y) in res.chunks(plan.runs as usize).enumerate() {
        let (reach, way) = (&REACH[k / WAYS.len()], WAYS[k % WAYS.len()]);
        if k % WAYS.len() == 0 {
            writeln!(out, "\nWe are heard: {} ({:.0}% at 20 dB when nobody else calls)", reach.name, 100.0 * reach.base)?;
        }
        let avg = |f: &dyn Fn(&Tally) -> f64| y.iter().map(|y| f(&y.1)).sum::<f64>() / y.len() as f64;
        let mut sc: Vec<u32> = y.iter().map(|y| y.1.score).collect();
        sc.sort_unstable();
        writeln!(
            out,
            "  {way:<8} score {:6.0} ({}-{})  QSO {:5.1} = {:4.1}/h  pts {:5.1} x {:4.1}  calls {:5.1}  wrong {:3.1}  again {:4.1}  from before {:4.1}  not there {:4.1}",
            avg(&|y| y.score as f64),
            sc[0],
            sc[sc.len() - 1],
            avg(&|y| y.qsos as f64),
            avg(&|y| y.qsos as f64) / hours,
            avg(&|y| y.points as f64),
            avg(&|y| y.mults as f64),
            avg(&|y| y.calls as f64),
            avg(&|y| y.wrong_exch as f64),
            avg(&|y| y.again as f64),
            avg(&|y| y.prefilled as f64),
            avg(&|y| y.not_there as f64)
        )?;
        let total = y.iter().flat_map(|y| y.1.time).sum::<f64>();
        let time: Vec<String> = (0..5).map(|i| format!("{} {:.0}%", STAGES[i], 100.0 * y.iter().map(|y| y.1.time[i]).sum::<f64>() / total)).collect();
        let q: Vec<String> = (0..y[0].1.quarters.len()).map(|i| format!("{:.0}", avg(&|y| y.quarters[i] as f64))).collect();
        writeln!(out, "           time: {}; QSO by quarter hour: {}", time.join(", "), q.join(" "))?;
    }
    if plan.log {
        let k = plan.runs as usize * WAYS.len(); // medium, ranking, first run
        writeln!(out, "\nContacts of one run (ranking, heard: {}):", REACH[1].name)?;
        for l in &res[k].1.lines {
            writeln!(out, "{l}")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Contest;

    /// DL1A calls every 20 s; every other time JA1A answers it.
    fn band() -> (Vec<Word>, HashMap<String, Vec<(f64, f64)>>) {
        let mut v = Vec::new();
        for k in 0..40 {
            let mut say = |dt: f64, text: &str| {
                v.push(Word { t: 1000.0 + 20.0 * k as f64 + dt, channel: 1, freq_hz: 7_020e3, snr_db: 25.0, conf: 1.0, text: text.into(), late: 1.0 })
            };
            say(0.0, "TEST");
            say(1.0, "DL1A");
            say(2.0, "DL1A");
            if k % 2 == 1 {
                say(5.0, "JA1A");
                say(8.0, "JA1A");
                say(9.0, "5NN");
                say(10.0, "28");
                say(13.0, "5NN");
                say(14.0, "45");
                say(16.0, "TU");
            }
        }
        (v, HashMap::from([("DL1A".to_string(), vec![(1000.0 - DELAY, 7_020e3), (1400.0, 7_020e3), (1800.0, 7_020e3)])]))
    }

    fn setup() -> Setup {
        Setup { contest: Contest::built_in("ninea"), cty: cty::Cty::parse(cty::SAMPLE), me: cty::Cty::parse(cty::SAMPLE).lookup("SQ5TK").unwrap().clone(), mycall: "SQ5TK".into(), goal_points: 100.0, goal_mults: 10.0, every: 0.0 }
    }

    #[test]
    fn when_a_station_listens() {
        let (words, rbn) = band();
        let su = setup();
        let w = World::new(&words, &rbn, &su, su.cty.lookup("SQ5TK").unwrap());
        let v = &w.stations["DL1A"];
        assert_eq!((w.stations.len(), v.len()), (1, 41)); // the last TU counts too
        assert_eq!(v[2], Opening { t: 1042.0 - DELAY, freq_hz: 7_020e3, answered: false, next: Some(1061.0 - DELAY), read: None });
        assert_eq!(v[3], Opening { t: 1062.0 - DELAY, freq_hz: 7_020e3, answered: true, next: Some(1076.0 - DELAY), read: Some("28".into()) });
        assert_eq!(w.truth["DL1A"], "28");
    }

    #[test]
    fn works_a_station_once() {
        let (words, rbn) = band();
        let su = setup();
        let me = su.cty.lookup("SQ5TK").unwrap();
        let world = World::new(&words, &rbn, &su, me);
        let plan = Plan { tries: 3, pause: 60.0, quiet: 25.0, wait: 25.0, runs: 1, log: true, stations: None };
        let split: Vec<Vec<String>> = words.iter().map(|w| copy::split_report(&w.text)).collect();
        for way in WAYS {
            let sim = Sim { world: &world, su: &su, me, plan: &plan, way, reach: Reach { name: "", base: 0.999, by_snr: 0.0 }, seed: 1 };
            let y = sim.run(&words, &split);
            assert_eq!((y.qsos, y.good, y.wrong_exch), (1, 1, 0), "{:?}", y.lines);
            assert!(y.score > 0);
        }
    }

    #[test]
    fn luck_is_even() {
        let n = 2000;
        let m = (0..n).map(|i| luck(i, "DL1A", i * 3)).sum::<f64>() / n as f64;
        assert!((m - 0.5).abs() < 0.03, "{m}");
    }
}
