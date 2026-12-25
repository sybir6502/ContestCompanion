//! What was read in a recording, how much of it is right, and how the ranking
//! does against simpler ways of choosing. Nothing is transmitted.

use crate::feed::Event;
use crate::{copy, cty, log, rank, rules};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::io::Write;

pub struct Setup {
    pub contest: rules::Contest,
    pub cty: cty::Cty,
    pub mycall: String,
    /// Where we are.
    pub me: crate::cty::Place,
    /// Expected result of the whole contest.
    pub goal_points: f64,
    pub goal_mults: f64,
    /// Show the list of stations to call this often [s] (0 = never).
    pub every: f64,
}

/// A way of choosing the next station, tried on a recording. Nothing is
/// transmitted: whether a call succeeds is drawn from the same chance the
/// ranking assumes, so this compares ways of choosing, not real results.
struct Dry {
    name: &'static str,
    log: log::Log,
    busy_until: f64,
    freq_hz: f64,
    calls: u32,
    seed: u64,
    /// Not called again for a while after a call without an answer.
    failed: Vec<(String, f64)>,
}

impl Dry {
    fn random(&mut self) -> f64 {
        self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.seed >> 33) as f64 / (1u64 << 31) as f64
    }

    fn step(&mut self, st: &[rank::Station], cty: &cty::Cty, o: &rank::Outlook, t: f64) {
        if t < self.busy_until {
            return;
        }
        self.failed.retain(|f| t - f.1 < 60.0);
        let mut list = rank::rank(st, &self.log, cty, o, t);
        list.retain(|c| !self.failed.iter().any(|f| f.0 == c.station.call));
        let pick = match self.name {
            "loudest" => list.into_iter().max_by(|a, b| a.station.snr_db.total_cmp(&b.station.snr_db)),
            // Up the band from station to station, as by hand.
            "sweep" => {
                let up = |c: &rank::Choice| {
                    let d = c.station.freq_hz - self.freq_hz;
                    if d > 0.0 { d } else { d + 1e6 }
                };
                list.into_iter().min_by(|a, b| up(a).total_cmp(&up(b)))
            }
            _ => list.into_iter().next(),
        };
        let Some(c) = pick else { return };
        self.calls += 1;
        self.freq_hz = c.station.freq_hz;
        if self.random() < c.chance {
            self.busy_until = t + rank::T_TUNE + rank::T_QSO;
            let rcvd = c.station.exch.clone().or_else(|| self.log.contest.guess(&self.log.me, &c.station.call, cty.lookup(&c.station.call)?)).unwrap_or_default();
            self.log.add(cty, log::Qso { t, freq_hz: c.station.freq_hz, call: c.station.call, sent: String::new(), rcvd });
        } else {
            self.busy_until = t + rank::T_TUNE + rank::T_FAIL;
            self.failed.push((c.station.call, t));
        }
    }
}

/// How often stations are chosen in the dry run [s].
const STEP: f64 = 0.25;

/// Go through the words of a contest: what was read, how much of it agrees
/// with the country file, and which stations the ranking picks. With
/// `readings` every reading and every station coming and going is written.
pub fn report(events: impl Iterator<Item = Result<Event>>, su: &Setup, readings: bool, hours: f64, out: &mut dyn Write) -> Result<()> {
    const RUNS: u64 = 20;
    let me = su.cty.lookup(&su.mycall).with_context(|| format!("{}: country unknown", su.mycall))?.clone();
    let mut copy = copy::Copy::new(su.contest, me.clone(), &su.cty);
    let mut dry: Vec<Dry> = ["ranking", "loudest", "sweep"]
        .iter()
        .flat_map(|n| (0..RUNS).map(move |i| (*n, i)))
        .map(|(name, i)| Dry {
            name,
            log: log::Log::new(su.contest, me.clone()),
            busy_until: 0.0,
            freq_hz: 0.0,
            calls: 0,
            seed: 1 + i * 7919,
            failed: Vec::new(),
        })
        .collect();
    let (mut start, mut next_list, mut stepped, mut looked) = (0.0, 0.0, 0.0, 0.0);
    let mut known: BTreeMap<String, f64> = BTreeMap::new();
    let mut seen: BTreeMap<String, f64> = BTreeMap::new();
    for e in events {
        let e = e?;
        let t = e.t();
        if start == 0.0 {
            start = t;
            next_list = t + su.every;
        }
        let mut got = copy.tick(t);
        if let Event::Word(w) = &e {
            got.extend(copy.feed(w));
        }
        if readings {
            for r in &got {
                let g = su.cty.lookup(&r.call).and_then(|p| su.contest.guess(&su.me, &r.call, p));
                let mark = if g.is_some_and(|g| g != r.exch) { "  <-- table differs" } else { "" };
                writeln!(out, "{} {:9.2} {} {:<10} {} {:.2} {} {:.0} dB{mark}", log::utc_hms(r.t), r.freq_hz / 1e3, if r.runner { "run" } else { "ans" }, r.call, r.exch, r.conf, r.raw, r.snr_db)?;
            }
        }
        if t - stepped < STEP {
            continue;
        }
        stepped = t;
        let st = copy.stations(t);
        if t - looked >= 1.0 {
            looked = t;
            let now: BTreeMap<String, f64> = st.iter().map(|s| (s.call.clone(), s.freq_hz)).collect();
            if readings {
                for (c, f) in now.iter().filter(|c| !known.contains_key(c.0)) {
                    writeln!(out, "{} {:9.2} on  {c}", log::utc_hms(t), f / 1e3)?;
                }
                for (c, f) in known.iter().filter(|c| !now.contains_key(c.0)) {
                    writeln!(out, "{} {:9.2} off {c}", log::utc_hms(t), f / 1e3)?;
                }
            }
            seen.extend(now.clone());
            known = now;
        }
        let o = rank::Outlook { goal_points: su.goal_points, goal_mults: su.goal_mults, done: (t - start) / (3600.0 * hours) };
        for d in &mut dry {
            d.step(&st, &su.cty, &o, t);
        }
        if su.every > 0.0 && t >= next_list {
            next_list += su.every;
            let d = &dry[0];
            writeln!(out, "--- {} UTC, {} stations running, dry run: {}", log::utc_hms(t), st.len(), d.log.summary())?;
            table(&rank::rank(&st, &d.log, &su.cty, &o, t), &copy, t, out)?;
        }
    }

    agreement(&copy, su, out)?;
    let with = seen.keys().filter(|c| copy.exchange(c).is_some()).count();
    writeln!(out, "Running stations: {}, exchange known before calling: {with}", seen.len())?;
    for (call, f) in &seen {
        let r: Vec<&str> = copy.readings.get(call).into_iter().flatten().map(|r| r.exch.as_str()).collect();
        let g = su.cty.lookup(call).and_then(|p| su.contest.guess(&su.me, call, p));
        writeln!(out, "  {call:<10} {:8.2}  table {:<3} read {:<4} {}", f / 1e3, g.as_deref().unwrap_or("-"), copy.exchange(call).as_deref().unwrap_or("?"), r.join(" "))?;
    }
    for d in dry.chunks(RUNS as usize) {
        let avg = |f: &dyn Fn(&Dry) -> f64| d.iter().map(f).sum::<f64>() / RUNS as f64;
        writeln!(
            out,
            "Dry run, {:<8} calls {:5.1}  QSO {:5.1}  pts {:6.1}  mult {:5.1}  score {:7.0}",
            d[0].name,
            avg(&|d| d.calls as f64),
            avg(&|d| d.log.qsos.len() as f64),
            avg(&|d| d.log.points as f64),
            avg(&|d| d.log.mult_count() as f64),
            avg(&|d| d.log.score() as f64)
        )?;
    }
    Ok(())
}

/// The best stations to call, one per line.
pub fn table(list: &[rank::Choice], copy: &copy::Copy, now: f64, out: &mut dyn Write) -> Result<()> {
    for c in list.iter().take(8) {
        let s = &c.station;
        writeln!(
            out,
            "    {:9.2} {:<10} {:3.0} dB  {:5.1}/min  {} pt  {:3.0}%  exch {:<4} {}",
            s.freq_hz / 1e3,
            s.call,
            s.snr_db,
            c.rate,
            c.points,
            100.0 * c.chance,
            copy.expects(&s.call, now).as_deref().unwrap_or("?"),
            c.new_mults.join(", ")
        )?;
    }
    Ok(())
}

/// Readings against the country file, where it tells the exchange. Large
/// countries have several zones, so the table is no judge of them.
fn agreement(copy: &copy::Copy, su: &Setup, out: &mut dyn Write) -> Result<()> {
    const SEVERAL_ZONES: &[&str] = &["UA", "UA9", "UN", "K", "VE", "BY", "VK", "PY", "LU", "JA", "SM", "LA", "OH"];
    let table = |call: &str| su.cty.lookup(call).filter(|p| !SEVERAL_ZONES.contains(&p.entity.as_str())).and_then(|p| su.contest.guess(&su.me, call, p));
    for (who, runner) in [("running", true), ("answering", false)] {
        write!(out, "Readings, {who}, confidence at least")?;
        for min in [0.0, 0.5, 0.8, 0.9, 0.95, 0.99] {
            let (mut n, mut ok) = (0, 0);
            for r in copy.readings.values().flatten().filter(|r| r.runner == runner && r.conf >= min) {
                if let Some(g) = table(&r.call) {
                    n += 1;
                    ok += (g == r.exch) as u32;
                }
            }
            write!(out, "  {min}: {ok}/{n} = {:.0}%", 100.0 * ok as f64 / n.max(1) as f64)?;
        }
        writeln!(out)?;
    }
    let (mut n, mut ok) = (0, 0);
    for call in copy.readings.keys() {
        if let (Some(g), Some(e)) = (table(call), copy.majority(call)) {
            n += 1;
            ok += (g == e) as u32;
        }
    }
    writeln!(out, "Stations with an exchange from repeated readings (table not used): {ok}/{n} = {:.0}%", 100.0 * ok as f64 / n.max(1) as f64)?;
    Ok(())
}
