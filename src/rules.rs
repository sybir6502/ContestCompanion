//! Contest rules as seen from a European station: what the other side sends,
//! what a contact is worth, what counts as a multiplier. They are in files,
//! `contests/*.toml`, described in `contests/README.md`; here is what the
//! files refer to by name, and what makes sense of them.
//!
//! CQ WW IX.12 and 9A DX say that a human must start every change of
//! frequency, every call and every log entry; ARRL asks for
//! "contemporaneous direct initiation by both operators". Nothing in this
//! program does any of these by itself.

use crate::cty::{Cty, Place};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Contests that come with the program.
const BUILT_IN: &[(&str, &str)] = &[
    ("cqww", include_str!("../contests/cqww.toml")),
    ("wpx", include_str!("../contests/wpx.toml")),
    ("iaru", include_str!("../contests/iaru.toml")),
    ("arrldx", include_str!("../contests/arrldx.toml")),
    ("spdx", include_str!("../contests/spdx.toml")),
    ("ninea", include_str!("../contests/ninea.toml")),
    ("xmas", include_str!("../contests/xmas.toml")),
    ("ttc", include_str!("../contests/ttc.toml")),
    ("sac", include_str!("../contests/sac.toml")),
    ("lzdx", include_str!("../contests/lzdx.toml")),
    ("okom", include_str!("../contests/okom.toml")),
    ("hadx", include_str!("../contests/hadx.toml")),
    ("rdxc", include_str!("../contests/rdxc.toml")),
    ("euhfc", include_str!("../contests/euhfc.toml")),
    ("wae", include_str!("../contests/wae.toml")),
];

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    name: String,
    cabrillo: String,
    /// Of short contests: UTC, "08:30", and length.
    start: Option<String>,
    minutes: Option<u32>,
    /// Minutes in which a station counts once per band.
    part: Option<u32>,
    /// Where contacts count [kHz], if not on all contest bands.
    #[serde(default)]
    segments: Vec<[f64; 2]>,
    #[serde(default)]
    moves_on: bool,
    multipliers_per_band: bool,
    /// By band: a new one counts this many times.
    #[serde(default)]
    multiplier_weight: BTreeMap<String, u32>,
    /// What we send, if not what the exchange rules say of our own country.
    send: Option<String>,
    /// Shown all the time: what the operator has to know.
    warning: Option<String>,
    exchange: Vec<Exchange>,
    points: Vec<Points>,
    #[serde(default)]
    bonus: Vec<Bonus>,
    multipliers: Vec<Multiplier>,
    #[serde(default)]
    lists: BTreeMap<String, Vec<String>>,
    /// By country: what its headquarters station sends.
    #[serde(default)]
    societies: BTreeMap<String, Vec<String>>,
}

/// All that is given has to be true.
#[derive(Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct When {
    /// Main prefixes of cty.dat.
    country: Option<Vec<String>>,
    not_country: Option<Vec<String>>,
    continent: Option<Vec<String>>,
    our_continent: Option<String>,
    own_country: Option<bool>,
    own_continent: Option<bool>,
    // These are not known before the exchange is.
    own_itu_zone: Option<bool>,
    headquarters: Option<bool>,
    bands: Option<Vec<String>>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    #[serde(default)]
    when: When,
    receive: String,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Points {
    #[serde(default)]
    when: When,
    points: u32,
}

/// More points at certain hours, "Sat 23:00".
#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bonus {
    start: String,
    end: String,
    points: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
enum Count {
    #[serde(rename = "cq zone")]
    CqZone,
    #[serde(rename = "itu zone")]
    ItuZone,
    /// As CQ counts them: DXCC and WAE.
    #[serde(rename = "country")]
    Country,
    #[serde(rename = "dxcc country")]
    Dxcc,
    #[serde(rename = "prefix")]
    Prefix,
    /// A digit of the call in a country, as Scandinavian contests count.
    #[serde(rename = "call area")]
    CallArea,
    #[serde(rename = "call")]
    Call,
    #[serde(rename = "exchange")]
    Exchange,
    #[serde(rename = "society")]
    Society,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Multiplier {
    #[serde(default)]
    when: When,
    count: Count,
    /// Put in front of it, to tell a zone from a number.
    label: Option<String>,
    /// Exchanges that are none.
    #[serde(default)]
    except: Vec<String>,
}

/// A contest, ready for use.
#[derive(Debug, PartialEq)]
struct Rules {
    id: String,
    f: File,
    /// What the exchange rules say, in the same order; `None`: does not count.
    fields: Vec<Option<Field>>,
    start: Option<f64>,
    /// Minutes since Sunday 0000 UTC, and points.
    bonus: Vec<(u32, u32, u32)>,
}

/// Loaded once and kept until the end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contest(&'static Rules);

/// What follows the report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Field {
    CqZone,
    ItuZone,
    Serial,
    /// DOK, the local branch of a DARC member, or NM: no member.
    Dok,
    /// Two digits: year of the first licence.
    Year,
    /// One of a list: states, counties.
    Code(&'static Vec<String>),
    /// ITU zone, or the society of a headquarters station.
    ZoneOrSociety(Societies),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Societies {
    by_country: &'static BTreeMap<String, Vec<String>>,
    officials: &'static [String],
}

/// Whether a call is that of a headquarters station: SN0HQ, NU1AW.
fn is_hq(call: &str) -> bool {
    call.split('/').any(|p| p.ends_with("HQ") || p == "NU1AW")
}

/// D23, sent as D23 or with cut digits, or NM. Special ones (25SCPO) are in
/// no list, so they are not told from misreadings: see `typed`.
fn dok(w: &str) -> Option<String> {
    if w == "NM" {
        return Some(w.into());
    }
    let mut c = w.chars();
    let area = c.next().filter(char::is_ascii_alphabetic)?;
    let n: String = c.map(|c| match c { 'T' | 'O' => '0', 'N' => '9', c => c }).collect();
    (n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit()) && n != "00").then(|| format!("{area}{n}"))
}

/// Prefix as CQ WPX counts it: SQ5TK is SQ5, DL/SQ5TK is DL0, SQ5TK/3 is SQ3.
pub fn wpx(call: &str) -> String {
    let upto_digit = |s: &str| match s.rfind(|c: char| c.is_ascii_digit()) {
        Some(i) if i > 0 => s[..=i].to_string(),
        // No number, or only one in front: XEFTJW, 9A.
        _ => format!("{}0", s.get(..2).unwrap_or(s)),
    };
    let parts: Vec<&str> = call.split('/').filter(|p| !p.is_empty()).collect();
    let digit = parts.iter().skip(1).find(|p| p.len() == 1 && p.as_bytes()[0].is_ascii_digit());
    let part = crate::cty::where_it_is(&parts);
    match digit {
        Some(d) => format!("{}{d}", upto_digit(part).trim_end_matches(|c: char| c.is_ascii_digit())),
        None => upto_digit(part),
    }
}

/// Country and call area: SM3 for SK3W, LA0 for LA/G3XYZ, OZ1 for OZ150A.
fn call_area(call: &str, p: &Place) -> String {
    let parts: Vec<&str> = call.split('/').filter(|p| !p.is_empty()).collect();
    let digit = |s: &str| s.chars().find(char::is_ascii_digit);
    // SM5XYZ/3 is in area 3. The first character of 7S3A is no area.
    let moved = parts.iter().skip(1).filter(|p| p.len() == 1).find_map(|p| digit(p));
    let own = crate::cty::where_it_is(&parts).get(1..).and_then(digit);
    format!("{}{}", p.dxcc(), moved.or(own).unwrap_or('0'))
}

/// A number with the usual cut digits (T, O = 0, N = 9, A = 1, ...).
/// E alone is no number: "E E" is how many operators say goodbye.
pub fn number(w: &str) -> Option<u32> {
    if w.len() > 5 || w.chars().all(|c| c == 'E') {
        return None;
    }
    w.chars().try_fold(0u32, |n, c| {
        let d = match c {
            '0'..='9' => c as u32 - '0' as u32,
            'T' | 'O' => 0,
            'A' => 1,
            'U' => 2,
            'V' => 3,
            'E' => 5,
            'B' => 7,
            'D' => 8,
            'N' => 9,
            _ => return None,
        };
        Some(n * 10 + d)
    })
}

impl Field {
    pub fn is_number(self) -> bool {
        matches!(self, Field::CqZone | Field::ItuZone | Field::Serial | Field::Year | Field::ZoneOrSociety(_))
    }

    /// Another one in every contact, or the same all the time.
    pub fn is_serial(self) -> bool {
        self == Field::Serial
    }

    /// Some that are sent, for made-up stations.
    pub fn examples(self) -> Vec<&'static str> {
        match self {
            Field::Code(l) => l.iter().map(String::as_str).collect(),
            Field::Dok => vec!["D23", "F07", "K44", "S59", "V10", "Z90", "I02", "NM"],
            Field::Year => vec!["82", "76", "05", "19", "99", "68", "11"],
            _ => vec!["28", "8", "45"],
        }
    }

    /// The question for it.
    pub fn question(self) -> &'static str {
        if self == Field::Dok { "DOK?" } else { "NR?" }
    }

    /// The same as `parse` for what the operator has typed: also what no
    /// list has, a special DOK or a society.
    pub fn typed(self, w: &str) -> Option<String> {
        let free = matches!(self, Field::Dok | Field::ZoneOrSociety(_)) && (2..=8).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_alphanumeric()) && w.bytes().any(|b| b.is_ascii_alphabetic());
        self.parse(w).or_else(|| free.then(|| w.to_string()))
    }

    /// Whether `w` may be the beginning of it, the rest being sent after a
    /// gap: "D 23", "D2 3".
    pub fn begins(self, w: &str) -> bool {
        self == Field::Dok && w.len() <= 2 && ["", "1", "11"].iter().any(|r| dok(&format!("{w}{r}")).is_some())
    }

    /// `w` in the form it is logged in, if it can be this field.
    pub fn parse(self, w: &str) -> Option<String> {
        let zone = |max| number(w).filter(|n| w.len() <= 2 && (1..=max).contains(n)).map(|n| n.to_string());
        match self {
            Field::CqZone => zone(40),
            Field::ItuZone => zone(90),
            Field::Serial => number(w).filter(|n| (1..=9999).contains(n)).map(|n| n.to_string()),
            Field::Code(l) => l.iter().find(|x| *x == w).cloned(),
            Field::Dok => dok(w),
            Field::Year => number(w).filter(|_| w.len() == 2).map(|n| format!("{n:02}")),
            // UBA would be a number too.
            Field::ZoneOrSociety(s) => s.officials.iter().chain(s.by_country.values().flatten()).find(|x| *x == w).cloned().or_else(|| zone(90)),
        }
    }
}

pub const BANDS: [(&str, f64, f64); 6] = [
    ("160m", 1.8e6, 2.0e6),
    ("80m", 3.5e6, 3.8e6),
    ("40m", 7.0e6, 7.3e6),
    ("20m", 14.0e6, 14.35e6),
    ("15m", 21.0e6, 21.45e6),
    ("10m", 28.0e6, 29.7e6),
];

/// Contest band of a frequency, as an index of `BANDS`.
pub fn band(hz: f64) -> Option<usize> {
    BANDS.iter().position(|b| (b.1..=b.2).contains(&hz))
}

/// "08:30" in minutes.
fn clock(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(60 * h + m)
}

/// "Sat 23:00" in minutes since Sunday 0000.
fn week(s: &str) -> Option<u32> {
    let (day, time) = s.split_once(' ')?;
    let d = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].iter().position(|x| *x == day)?;
    Some(d as u32 * 1440 + clock(time)?)
}

/// A station, as far as rules look at it.
struct Seen<'a> {
    me: &'a Place,
    call: &'a str,
    p: &'a Place,
    exch: Option<&'a str>,
    field: Option<Field>,
    band: Option<usize>,
}

impl Seen<'_> {
    fn headquarters(&self) -> bool {
        matches!(self.field, Some(Field::ZoneOrSociety(_))) && self.exch.map_or_else(|| is_hq(self.call), |x| x.parse::<u8>().is_err())
    }

    /// As received; else from the country file.
    fn itu(&self) -> u8 {
        let sent = matches!(self.field, Some(Field::ItuZone | Field::ZoneOrSociety(_)));
        self.exch.filter(|_| sent).and_then(|x| x.parse().ok()).unwrap_or(self.p.itu)
    }

    fn cq(&self) -> u8 {
        self.exch.filter(|_| self.field == Some(Field::CqZone)).and_then(|x| x.parse().ok()).unwrap_or(self.p.cq)
    }
}

impl When {
    fn holds(&self, s: &Seen) -> bool {
        let has = |v: &Vec<String>, x: &str| v.iter().any(|c| c == x);
        let is = |want: Option<bool>, x: bool| want.is_none_or(|w| w == x);
        self.country.as_ref().is_none_or(|v| has(v, &s.p.entity))
            && self.not_country.as_ref().is_none_or(|v| !has(v, &s.p.entity))
            && self.continent.as_ref().is_none_or(|v| has(v, &s.p.cont))
            && self.our_continent.as_ref().is_none_or(|c| *c == s.me.cont)
            && is(self.own_country, s.p.entity == s.me.entity)
            && is(self.own_continent, s.p.cont == s.me.cont)
            && (self.own_itu_zone.is_none() || is(self.own_itu_zone, s.itu() == s.me.itu))
            && (self.headquarters.is_none() || is(self.headquarters, s.headquarters()))
            && self.bands.as_ref().is_none_or(|v| s.band.is_some_and(|b| has(v, BANDS[b].0)))
    }

    /// Names that do not exist would never be true, and nobody would notice.
    fn check(&self) -> Result<()> {
        const CONTINENTS: &[&str] = &["EU", "AS", "AF", "NA", "SA", "OC"];
        for c in self.continent.iter().flatten().chain(&self.our_continent) {
            ensure!(CONTINENTS.contains(&c.as_str()), "continent {c:?}: one of {}", CONTINENTS.join(", "));
        }
        for b in self.bands.iter().flatten() {
            ensure!(BANDS.iter().any(|x| x.0 == b), "band {b:?}: one of {}", BANDS.map(|b| b.0).join(", "));
        }
        Ok(())
    }

    fn countries(&self) -> impl Iterator<Item = &String> {
        self.country.iter().chain(&self.not_country).flatten()
    }
}

/// The first rule that holds counts, so the last one has to be for the rest
/// and no other: what follows it would never be reached.
fn check_order(what: &str, all: &[&When]) -> Result<()> {
    let free = |w: &When| *w == When::default();
    for (i, w) in all.iter().enumerate() {
        w.check().with_context(|| format!("[[{what}]] number {}", i + 1))?;
        ensure!(!free(w) || i + 1 == all.len(), "[[{what}]] number {} has no \"when\", so those after it are never reached", i + 1);
    }
    Ok(())
}

impl Rules {
    fn parse(id: &str, text: &str) -> Result<Rules> {
        let mut f: File = toml::from_str(text)?;
        let exchange: Vec<&When> = f.exchange.iter().map(|x| &x.when).collect();
        check_order("exchange", &exchange)?;
        for (i, w) in exchange.iter().enumerate() {
            ensure!(w.own_itu_zone.is_none() && w.headquarters.is_none() && w.bands.is_none(), "[[exchange]] number {}: only countries and continents can be asked for here", i + 1);
        }
        let points: Vec<&When> = f.points.iter().map(|x| &x.when).collect();
        check_order("points", &points)?;
        ensure!(points.last().is_some_and(|w| **w == When::default()), "the last [[points]] must have no \"when\": what is a contact worth that no other rule is for?");
        for (i, m) in f.multipliers.iter().enumerate() {
            m.when.check().with_context(|| format!("[[multipliers]] number {}", i + 1))?;
            ensure!(m.when.bands.is_none(), "[[multipliers]] number {}: bands can be asked for in [[points]] only", i + 1);
        }
        let start = f.start.as_ref().map(|s| clock(s).with_context(|| format!("start {s:?}: write it as \"08:30\""))).transpose()?;
        ensure!(start.is_some() == f.minutes.is_some(), "start and minutes: both or neither");
        ensure!(f.minutes != Some(0) && f.part != Some(0), "minutes and part cannot be 0");
        for [a, b] in &f.segments {
            ensure!(a < b && band(a * 1e3).is_some() && band(a * 1e3) == band(b * 1e3), "segment [{a}, {b}]: from, to in kHz, within one contest band");
        }
        ensure!(f.send.as_deref().is_none_or(|s| s == "serial"), "send: \"serial\", or leave it out");
        if let Some(b) = f.multiplier_weight.keys().find(|b| BANDS.iter().all(|x| x.0 != *b)) {
            bail!("multiplier_weight: band {b:?}: one of {}", BANDS.map(|b| b.0).join(", "));
        }
        ensure!(f.multiplier_weight.is_empty() || f.multipliers_per_band, "multiplier_weight needs multipliers_per_band = true");
        let mut bonus = Vec::new();
        for b in &f.bonus {
            let at = |s: &str| week(s).with_context(|| format!("bonus {s:?}: write it as \"Sat 23:00\""));
            bonus.push((at(&b.start)?, at(&b.end)?, b.points));
        }
        // Kept until the end of the program, as every `Field` refers to them.
        let lists: &'static BTreeMap<String, Vec<String>> = Box::leak(Box::new(std::mem::take(&mut f.lists)));
        let by_country: &'static BTreeMap<String, Vec<String>> = Box::leak(Box::new(std::mem::take(&mut f.societies)));
        for c in lists.values().chain(by_country.values()) {
            ensure!(!c.is_empty(), "an empty list");
            if let Some(x) = c.iter().find(|x| x.is_empty() || !x.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())) {
                bail!("{x:?} in a list: capital letters and digits only");
            }
        }
        let field = |name: &str| {
            Ok(Some(match name {
                "nothing" => return Ok(None),
                "serial" => Field::Serial,
                "cq zone" => Field::CqZone,
                "itu zone" => Field::ItuZone,
                "dok" => Field::Dok,
                "year" => Field::Year,
                "itu zone or society" => Field::ZoneOrSociety(Societies { by_country, officials: lists.get("officials").map_or(&[], Vec::as_slice) }),
                n => Field::Code(lists.get(n).with_context(|| format!("receive = {n:?}: not a list in [lists], nor one of serial, cq zone, itu zone, dok, year, itu zone or society, nothing"))?),
            }))
        };
        let fields = f.exchange.iter().map(|x| field(&x.receive)).collect::<Result<Vec<_>>>()?;
        ensure!(fields.iter().any(Option::is_some), "no contact would count: no [[exchange]]");
        Ok(Rules { id: id.into(), f, fields, start: start.map(f64::from), bonus })
    }

    /// Main prefixes that the country file does not have.
    fn unknown(&self, cty: &Cty) -> Vec<String> {
        let f = &self.f;
        let all = f.exchange.iter().map(|x| &x.when).chain(f.points.iter().map(|x| &x.when)).chain(f.multipliers.iter().map(|x| &x.when));
        all.flat_map(When::countries).filter(|c| !cty.has(c)).cloned().collect()
    }
}

/// Where the operator keeps contests of their own.
fn own_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".config/contest-companion/contests"))
}

/// The contests of `dir` and those built in, each as (name, where from, text).
/// One of `dir` replaces a built-in one of the same name.
fn sources(dir: Option<&Path>) -> Vec<(String, String, Result<String>)> {
    let mut v: Vec<(String, String, Result<String>)> = Vec::new();
    for f in dir.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|f| f.path()) {
        if f.extension().is_some_and(|x| x == "toml") && let Some(id) = f.file_stem() {
            v.push((id.to_string_lossy().to_lowercase(), f.display().to_string(), std::fs::read_to_string(&f).map_err(Into::into)));
        }
    }
    v.sort_by(|a, b| a.0.cmp(&b.0));
    for (id, text) in BUILT_IN {
        if !v.iter().any(|x| x.0 == *id) {
            v.push((id.to_string(), "built in".into(), Ok(text.to_string())));
        }
    }
    v
}

/// One line for every contest there is, with what is wrong with it.
pub fn list() -> String {
    let one = |(id, from, text): (String, String, Result<String>)| match text.and_then(|t| Rules::parse(&id, &t)) {
        Ok(r) if from == "built in" => format!("{id:<10} {}\n", r.f.name),
        Ok(r) => format!("{id:<10} {} ({from})\n", r.f.name),
        Err(e) => format!("{id:<10} cannot be used: {from}: {e:#}\n"),
    };
    sources(own_dir().as_deref()).into_iter().map(one).collect()
}

fn find(name: &str, dir: Option<&Path>) -> Result<(String, String, String)> {
    if name.ends_with(".toml") {
        let id = Path::new(name).file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        return Ok((id, name.into(), std::fs::read_to_string(name).with_context(|| name.to_string())?));
    }
    let mut all = sources(dir);
    let Some(i) = all.iter().position(|x| x.0 == name.to_lowercase()) else {
        bail!("contest {name:?} is not known. There are: {}", all.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(", "));
    };
    let (id, from, text) = all.swap_remove(i);
    Ok((id, from.clone(), text.context(from)?))
}

/// The file of a contest, to begin another one with.
pub fn text(name: &str) -> Result<String> {
    Ok(find(name, own_dir().as_deref())?.2)
}

impl Contest {
    /// By name, or by the path of its file.
    pub fn load(name: &str, cty: &Cty) -> Result<Contest> {
        let (id, from, text) = find(name, own_dir().as_deref())?;
        let r = Rules::parse(&id, &text).with_context(|| format!("contest {id}, {from}"))?;
        let bad = r.unknown(cty);
        ensure!(bad.is_empty(), "contest {id}, {from}: no such country in cty.dat: {} (its main prefix is needed, as DL for Germany)", bad.join(", "));
        if let Some(w) = &r.f.warning {
            eprintln!("{}: {w}", r.f.name);
        }
        // Only a missing hint, no reason to stop.
        let far: Vec<&str> = r.fields.iter().filter_map(|f| match f { Some(Field::ZoneOrSociety(s)) => Some(s.by_country.keys()), _ => None }).flatten().filter(|c| !cty.has(c)).map(String::as_str).collect();
        if !far.is_empty() {
            eprintln!("Contest {id}, {from}: [societies] has countries that cty.dat does not: {}", far.join(", "));
        }
        Ok(Contest(Box::leak(Box::new(r))))
    }

    #[cfg(test)]
    pub fn built_in(id: &str) -> Contest {
        Contest(Box::leak(Box::new(Rules::parse(id, BUILT_IN.iter().find(|b| b.0 == id).unwrap().1).unwrap())))
    }

    pub fn id(self) -> &'static str {
        &self.0.id
    }

    /// As it is called in a Cabrillo log.
    pub fn cabrillo(self) -> &'static str {
        &self.0.f.cabrillo
    }

    fn seen<'a>(self, me: &'a Place, call: &'a str, p: &'a Place, exch: Option<&'a str>, band: Option<usize>) -> Seen<'a> {
        Seen { me, call, p, exch, field: self.field(me, p), band }
    }

    /// What a station at `p` sends after the report; `None` if a contact
    /// with it does not count.
    pub fn field(self, me: &Place, p: &Place) -> Option<Field> {
        let s = Seen { me, call: "", p, exch: None, field: None, band: None };
        self.0.f.exchange.iter().zip(&self.0.fields).find(|(x, _)| x.when.holds(&s)).and_then(|x| *x.1)
    }

    /// Whether we send a serial number.
    pub fn numbers(self, me: &Place) -> bool {
        self.0.f.send.is_some() || self.field(me, me) == Some(Field::Serial)
    }

    /// Whether everybody sends a serial number.
    pub fn all_numbers(self) -> bool {
        self.0.fields.iter().all(|f| *f == Some(Field::Serial))
    }

    /// The exchange, if the country file tells it (a hint, not a reading).
    pub fn guess(self, me: &Place, call: &str, p: &Place) -> Option<String> {
        match self.field(me, p)? {
            Field::CqZone => Some(p.cq.to_string()),
            Field::ZoneOrSociety(_) if call == "NU1AW" => Some("IARU".into()),
            Field::ZoneOrSociety(s) if is_hq(call) => s.by_country.get(&p.entity)?.first().cloned(),
            Field::ItuZone | Field::ZoneOrSociety(_) => Some(p.itu.to_string()),
            _ => None,
        }
    }

    /// What `call` at `p` can send, empty if anything goes: no zone its
    /// country does not have. A portable station may, so this calls for a
    /// second reading, not for a refusal.
    pub fn allowed(self, me: &Place, cty: &Cty, call: &str, p: &Place) -> Vec<String> {
        let zones = cty.zones(p).iter();
        match self.field(me, p) {
            Some(Field::CqZone) => zones.map(|z| z.0.to_string()).collect(),
            Some(Field::ItuZone) => zones.map(|z| z.1.to_string()).collect(),
            Some(Field::ZoneOrSociety(s)) if !is_hq(call) => zones.map(|z| z.1.to_string()).chain(s.officials.iter().cloned()).collect(),
            _ => Vec::new(),
        }
    }

    /// What a contact counts. `exch` is what was received, if anything was.
    pub fn points(self, me: &Place, call: &str, p: &Place, exch: Option<&str>, band: usize, t: f64) -> u32 {
        let s = self.seen(me, call, p, exch, Some(band));
        let n = self.0.f.points.iter().find(|r| r.when.holds(&s)).map_or(0, |r| r.points);
        // 1970-01-01 was a Thursday.
        let now = ((t / 60.0) as i64 + 4 * 1440).rem_euclid(7 * 1440) as u32;
        let more = |b: &&(u32, u32, u32)| if b.0 <= b.1 { (b.0..b.1).contains(&now) } else { now >= b.0 || now < b.1 };
        n + self.0.bonus.iter().filter(more).map(|b| b.2).sum::<u32>()
    }

    /// Part of the contest in which a station counts once per band.
    pub fn stage(self, t: f64) -> i64 {
        self.0.f.part.map_or(0, |m| (t / (60.0 * m as f64)) as i64)
    }

    /// Length of a part [min], if it has parts.
    pub fn part(self) -> Option<f64> {
        self.0.f.part.map(f64::from)
    }

    /// Length of a short contest [min].
    pub fn length(self) -> Option<f64> {
        self.0.f.minutes.map(f64::from)
    }

    /// Minutes since the start, where that is known.
    pub fn minutes(self, t: f64) -> Option<f64> {
        let (start, long) = (self.0.start?, self.length()?);
        let m = (t / 60.0 - start).rem_euclid(1440.0);
        (m <= long + 10.0).then_some(m)
    }

    /// Whether a station that called CQ has to leave the frequency after
    /// the contact.
    pub fn moves_on(self) -> bool {
        self.0.f.moves_on
    }

    /// Whether multipliers count again on every band.
    pub fn mults_per_band(self) -> bool {
        self.0.f.multipliers_per_band
    }

    /// How many times a multiplier counts on this band.
    pub fn mult_weight(self, band: usize) -> u32 {
        self.0.f.multiplier_weight.get(BANDS[band].0).copied().unwrap_or(1)
    }

    pub fn warning(self) -> Option<&'static str> {
        self.0.f.warning.as_deref()
    }

    /// Whether a contact on this frequency counts.
    pub fn allows(self, hz: f64) -> bool {
        let s = &self.0.f.segments;
        if s.is_empty() { band(hz).is_some() } else { s.iter().any(|[a, b]| (a * 1e3..=b * 1e3).contains(&hz)) }
    }

    /// Multipliers of a contact. `exch` is what was received or is expected;
    /// without it only those the callsign tells.
    pub fn mults(self, me: &Place, call: &str, p: &Place, exch: Option<&str>) -> Vec<String> {
        let s = self.seen(me, call, p, exch, None);
        let one = |m: &Multiplier| {
            let x = match m.count {
                Count::CqZone => format!("zone {}", s.cq()),
                Count::ItuZone => format!("zone {}", s.itu()),
                Count::Country => p.entity.clone(),
                Count::Dxcc => p.dxcc().to_string(),
                Count::Prefix => wpx(call),
                Count::CallArea => call_area(call, p),
                Count::Call => call.to_string(),
                Count::Exchange => exch?.to_string(),
                Count::Society => exch.map(String::from).or_else(|| self.guess(me, call, p)).unwrap_or_else(|| call.to_string()),
            };
            (!m.except.contains(&x)).then(|| m.label.as_ref().map_or(x.clone(), |l| format!("{l} {x}")))
        };
        self.0.f.multipliers.iter().filter(|m| m.when.holds(&s)).filter_map(one).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cty::{Cty, SAMPLE};

    #[test]
    fn zones_a_country_has() {
        let c = crate::cty::Cty::parse(crate::cty::SAMPLE);
        let p = |call: &str| c.lookup(call).unwrap();
        let can = |k: Contest, call: &str, e: &str| {
            let v = k.allowed(p("SQ5TK"), &c, call, p(call));
            v.is_empty() || v.iter().any(|x| x == e)
        };
        let ok = |call: &str, e: &str| can(Contest::built_in("ninea"), call, e);
        assert!(ok("UA9CT", "34") && ok("UA9CT", "30") && !ok("UA9CT", "1") && !ok("DL1A", "8") && ok("9A1A", "ZG"));
        assert!(can(Contest::built_in("cqww"), "W1AW", "3") && !can(Contest::built_in("cqww"), "W1AW", "14"));
        assert!(can(Contest::built_in("iaru"), "SP4Z", "28") && can(Contest::built_in("iaru"), "SP4Z", "R1") && !can(Contest::built_in("iaru"), "SP4Z", "29") && can(Contest::built_in("iaru"), "SN0HQ", "PZK"));
    }

    #[test]
    fn exchanges() {
        assert_eq!(Field::ItuZone.parse("28").as_deref(), Some("28"));
        assert_eq!(Field::CqZone.parse("T5").as_deref(), Some("5"));
        assert_eq!(Field::CqZone.parse("A5").as_deref(), Some("15"));
        assert_eq!(Field::CqZone.parse("41"), None);
        assert_eq!(Field::Serial.parse("TT7").as_deref(), Some("7"));
        assert_eq!(Field::Serial.parse("1N3").as_deref(), Some("193"));
        assert_eq!(Field::ItuZone.parse("UD").as_deref(), Some("28"));
        assert_eq!(Field::Serial.parse("TAE").as_deref(), Some("15"));
        assert_eq!(Field::Serial.parse("EE"), None);
        let c = Cty::parse(SAMPLE);
        let f = |k: &str, call: &str| Contest::built_in(k).field(c.lookup("SQ5TK").unwrap(), c.lookup(call).unwrap()).unwrap();
        assert_eq!(f("ninea", "9A1A").parse("ZG").as_deref(), Some("ZG"));
        assert_eq!(f("arrldx", "K1A").parse("ZG"), None);
    }

    #[test]
    fn points_and_multipliers() {
        let c = Cty::parse(SAMPLE);
        let at = |s: &str| c.lookup(s).unwrap();
        let me = at("SQ5TK");
        let sat = 1_797_688_876.0; // 2026-12-19 14:01 UTC, Saturday
        let pts = |k: Contest, s: &str, b: usize, t: f64| k.points(me, s, at(s), None, b, t);
        assert_eq!(pts(Contest::built_in("cqww"), "SP4Z", 2, sat), 0);
        assert_eq!(pts(Contest::built_in("cqww"), "DL1A", 2, sat), 1);
        assert_eq!(pts(Contest::built_in("cqww"), "JA1A", 2, sat), 3);
        assert_eq!(pts(Contest::built_in("spdx"), "SP4Z", 2, sat), 0);
        assert_eq!(pts(Contest::built_in("spdx"), "K1A", 2, sat), 3);
        assert_eq!(pts(Contest::built_in("arrldx"), "DL1A", 2, sat), 0);
        assert_eq!(pts(Contest::built_in("ninea"), "9A1A", 2, sat), 10);
        assert_eq!(pts(Contest::built_in("ninea"), "9A1A", 3, sat), 6);
        assert_eq!(pts(Contest::built_in("ninea"), "SP4Z", 2, sat), 2);
        assert_eq!(pts(Contest::built_in("ninea"), "SP4Z", 2, sat + 9.0 * 3600.0), 4); // 23:01 Saturday
        assert_eq!(pts(Contest::built_in("ninea"), "SP4Z", 2, sat + 15.0 * 3600.0), 2); // 05:01 Sunday
        assert_eq!(Contest::built_in("cqww").mults(me, "DL1A", at("DL1A"), Some("14")), ["zone 14", "DL"]);
        assert_eq!(Contest::built_in("spdx").mults(me, "IT9A", at("IT9A"), Some("33")), ["I"]);
        assert_eq!(Contest::built_in("ninea").mults(me, "9A1A", at("9A1A"), Some("ZG")), ["9A", "county ZG"]);
        assert!(matches!(Contest::built_in("ninea").field(me, at("9A1A")), Some(Field::Code(_))));
        assert_eq!(Contest::built_in("arrldx").field(me, at("DL1A")), None);
        assert_eq!(band(7_030_000.0), Some(2));
        assert_eq!(band(10_110_000.0), None);
        assert!(Contest::built_in("ttc").allows(3_530e3) && !Contest::built_in("ttc").allows(3_560e3) && !Contest::built_in("ttc").allows(14_020e3));
    }

    #[test]
    fn prefixes() {
        for (call, p) in [
            ("SQ5TK", "SQ5"), ("HG19A", "HG19"), ("LY1000A", "LY1000"), ("9A1A", "9A1"), ("3Z0X", "3Z0"), ("S50A", "S50"), ("WD8X", "WD8"),
            ("XEFTJW", "XE0"), ("RAEM", "RA0"), ("PA/N8BJQ", "PA0"), ("SQ5TK/9A", "9A0"), ("KH9/N8BJQ", "KH9"), ("N8BJQ/KH9", "KH9"),
            ("SQ5TK/P", "SQ5"), ("SQ5TK/M", "SQ5"), ("W1AW/3", "W3"), ("F/SQ5TK", "F0"), ("DL1A/QRP", "DL1"),
        ] {
            assert_eq!(wpx(call), p, "{call}");
        }
    }

    #[test]
    fn doks() {
        let p = |w: &str| Field::Dok.parse(w);
        assert_eq!(p("D23").as_deref(), Some("D23"));
        assert_eq!(p("AT1").as_deref(), Some("A01"));
        assert_eq!(p("S5N").as_deref(), Some("S59"));
        assert_eq!(p("NM").as_deref(), Some("NM"));
        for w in ["28", "TU", "D2", "D234", "DL1", "D00", "5NN", "TEST", "25SCPO"] {
            assert_eq!(p(w), None, "{w}");
        }
        assert_eq!(Field::Dok.typed("25SCPO").as_deref(), Some("25SCPO"));
        assert_eq!(Field::Dok.typed("123"), None);
        assert_eq!(Field::Serial.typed("PZK"), None);
        assert!(Field::Dok.begins("D") && Field::Dok.begins("D2") && Field::Dok.begins("N") && !Field::Dok.begins("5") && !Field::Dok.begins("TU"));
    }

    #[test]
    fn christmas_wpx_iaru() {
        let c = Cty::parse(SAMPLE);
        let at = |s: &str| c.lookup(s).unwrap();
        let me = at("SQ5TK");
        let k = Contest::built_in("xmas");
        assert_eq!((k.field(me, at("DL1A")), k.field(me, at("SP4Z"))), (Some(Field::Dok), Some(Field::Serial)));
        assert!(k.numbers(me) && !k.numbers(at("DL1A")) && Contest::built_in("wpx").numbers(me) && !Contest::built_in("iaru").numbers(me));
        assert_eq!(k.mults(me, "DL1A", at("DL1A"), Some("D23")), ["DL1", "DOK D23"]);
        assert_eq!(k.mults(me, "DL1A", at("DL1A"), Some("NM")), ["DL1"]);
        assert_eq!(k.mults(me, "SP4Z", at("SP4Z"), Some("17")), ["SP4"]);
        assert!(k.allows(3_510e3) && !k.allows(3_561e3) && k.allows(7_040e3) && !k.allows(7_005e3) && !k.allows(14_020e3));
        // 2026-12-26 08:30 UTC.
        assert_eq!((k.minutes(1_798_273_800.0), k.minutes(1_798_273_799.0)), (Some(0.0), None));

        let pts = |k: Contest, s: &str, x: Option<&str>, b: usize| k.points(me, s, at(s), x, b, 0.0);
        let w = Contest::built_in("wpx");
        assert_eq!([pts(w, "SP4Z", None, 2), pts(w, "SP4Z", None, 3)], [1, 1]);
        assert_eq!([pts(w, "DL1A", None, 2), pts(w, "DL1A", None, 3)], [2, 1]);
        assert_eq!([pts(w, "K1A", None, 2), pts(w, "K1A", None, 3)], [6, 3]);
        assert!(!w.mults_per_band());

        let i = Contest::built_in("iaru");
        assert_eq!([pts(i, "SP4Z", Some("28"), 2), pts(i, "DL1A", None, 2), pts(i, "UA1A", Some("29"), 2), pts(i, "K1A", Some("8"), 2)], [1, 1, 3, 5]);
        assert_eq!([pts(i, "K1A", Some("ARRL"), 2), pts(i, "DA0HQ", None, 2), pts(i, "K1A", Some("AC"), 2)], [1, 1, 1]);
        assert_eq!(i.guess(me, "SN0HQ", at("SN0HQ")).as_deref(), Some("PZK"));
        assert_eq!(i.guess(me, "SP4Z", at("SP4Z")).as_deref(), Some("28"));
        assert_eq!(i.mults(me, "DA0HQ", at("DA0HQ"), None), ["HQ DARC"]);
        assert_eq!(i.mults(me, "DA0HQ", at("DA0HQ"), Some("DARC")), ["HQ DARC"]);
        assert_eq!(i.mults(me, "K1A", at("K1A"), None), ["zone 8"]);
        let f = i.field(me, at("K1A")).unwrap();
        assert_eq!([f.parse("UBA"), f.parse("R1"), f.parse("2N"), f.parse("XYZ")], [Some("UBA".into()), Some("R1".into()), Some("29".into()), None]);
    }

    /// Nothing but these files is built in, and all of them.
    #[test]
    fn files() {
        let mut dir: Vec<String> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/contests")).unwrap().flatten().filter_map(|f| f.file_name().to_string_lossy().strip_suffix(".toml").map(String::from)).collect();
        let mut here: Vec<String> = BUILT_IN.iter().map(|b| b.0.to_string()).collect();
        (dir.sort(), here.sort());
        assert_eq!(dir, here);
        here.iter().for_each(|id| assert!(!Contest::built_in(id).cabrillo().is_empty()));
    }

    /// Every mistake is told, with the place where it is.
    #[test]
    fn mistakes() {
        let good = BUILT_IN.iter().find(|b| b.0 == "xmas").unwrap().1;
        let wrong = |from: &str, to: &str, says: &str| {
            assert!(good.contains(from), "{from}");
            let e = format!("{:#}", Rules::parse("xmas", &good.replacen(from, to, 1)).unwrap_err());
            assert!(e.contains(says), "{from} -> {to}: {e}");
        };
        wrong("moves_on", "moveson", "moveson");
        wrong("country =", "contry =", "contry");
        wrong("minutes = 150", "", "both or neither");
        wrong("\"08:30\"", "\"8.30\"", "08:30");
        wrong("[3510, 3560]", "[3560, 3510]", "segment");
        wrong("[3510, 3560]", "[3.510, 3.560]", "segment");
        wrong("receive = \"dok\"", "receive = \"county\"", "county");
        wrong("receive = \"serial\"", "", "receive");
        wrong("[[points]]\npoints = 1", "[[points]]\nwhen = { own_country = true }\npoints = 1", "last [[points]]");
        wrong("[[points]]\npoints = 1", "[[points]]\npoints = 1\n[[points]]\npoints = 2", "never reached");
        wrong("[[points]]\npoints = 1", "[[points]]\nwhen = { bands = [\"80\"] }\npoints = 1\n[[points]]\npoints = 2", "160m");
        wrong("count = \"prefix\"", "count = \"prefixes\"", "prefixes");
        let r = Rules::parse("x", &good.replace("[\"DL\"]", "[\"GER\"]")).unwrap();
        assert_eq!(r.unknown(&Cty::parse(SAMPLE)), ["GER", "GER"]);
    }

    /// Files of the operator come first, and add to those built in.
    #[test]
    fn own_files() {
        let dir = std::env::temp_dir().join(format!("contest-companion-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Club.toml"), text("ttc").unwrap().replace("points = 1", "points = 7")).unwrap();
        std::fs::write(dir.join("cqww.toml"), "nonsense").unwrap();
        let id = |n: &str| find(n, Some(&dir)).map(|f| f.0).map_err(|e| e.to_string());
        assert_eq!(id("club").unwrap(), "club");
        assert_eq!(id("CLUB").unwrap(), "club");
        assert_eq!(find("cqww", Some(&dir)).unwrap().2, "nonsense");
        assert_eq!(id("wpx").unwrap(), "wpx");
        assert!(id("clubb").unwrap_err().contains("club, "));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    const MORE: &str = "\
Sweden: 14: 18: EU: 61.2: -14.57: -1.0: SM:\n    7S,SA,SI,SK,SM;\n\
Norway: 14: 18: EU: 61.0: -9.0: -1.0: LA:\n    LA,LB;\n\
Denmark: 14: 18: EU: 56.0: -10.0: -1.0: OZ:\n    5P,OZ;\n\
Aland Islands: 15: 18: EU: 60.13: -20.37: -2.0: OH0:\n    OF0,OH0;\n\
Greenland: 40: 5: NA: 74.0: 42.78: 3.0: OX:\n    OX,XP;\n\
Bulgaria: 20: 28: EU: 42.83: -25.08: -2.0: LZ:\n    LZ;\n\
Czech Republic: 15: 28: EU: 50.0: -16.0: -1.0: OK:\n    OK,OL;\n\
Slovak Republic: 15: 28: EU: 49.0: -20.0: -1.0: OM:\n    OM;\n\
Hungary: 15: 28: EU: 47.12: -19.28: -1.0: HA:\n    HA,HG;\n";

    /// Points and multipliers worked out by hand from the rules.
    #[test]
    fn contests_of_neighbours() {
        let c = Cty::parse(&format!("{SAMPLE}{MORE}"));
        let at = |s: &str| c.lookup(s).unwrap_or_else(|| panic!("{s}"));
        let me = at("SQ5TK");
        // Points on 40 and on 20 m, and multipliers; nothing if it does not count.
        let of = |k: &str, call: &str, x: &str| {
            let k = Contest::built_in(k);
            let x = k.field(me, at(call))?.parse(x).unwrap_or_else(|| panic!("{call} {x}"));
            let n = |b| k.points(me, call, at(call), Some(&x), b, 0.0);
            Some((n(2), n(3), k.mults(me, call, at(call), Some(&x)).join(", ")))
        };
        let is = |k: &str, call: &str, x: &str, low: u32, high: u32, m: &str| assert_eq!(of(k, call, x), Some((low, high, m.to_string())), "{k} {call}");
        for (call, m) in [("SK3W", "SM3"), ("7S3A", "SM3"), ("SI3X", "SM3"), ("LA/G3XYZ", "LA0"), ("OZ150A", "OZ1"), ("5P1A", "OZ1"), ("OH0Z", "OH00"), ("SM5XYZ/3", "SM3")] {
            is("sac", call, "117", 1, 1, m);
        }
        is("sac", "OX3LX", "117", 3, 1, "OX3");
        assert_eq!(of("sac", "DL1A", "117"), None);

        is("lzdx", "LZ1A", "SF", 10, 10, "district SF");
        is("lzdx", "SP4Z", "28", 1, 1, "zone 28");
        is("lzdx", "K1A", "8", 3, 3, "zone 8");

        is("okom", "OK1A", "APA", 10, 10, "OK, county APA");
        is("okom", "OM3A", "BAA", 10, 10, "OM, county BAA");
        is("okom", "SP4Z", "5", 1, 1, "SP");
        is("okom", "DL1A", "5", 3, 3, "DL");
        is("okom", "JA1A", "5", 5, 5, "JA");

        is("hadx", "HA8A", "BE", 10, 10, "county BE");
        is("hadx", "SP4Z", "5", 2, 2, "SP");
        is("hadx", "JA1A", "5", 5, 5, "JA");

        is("rdxc", "UA1A", "SP", 10, 10, "UA, oblast SP");
        is("rdxc", "UA9CT", "SV", 10, 10, "UA9, oblast SV");
        is("rdxc", "SP4Z", "5", 2, 2, "SP");
        is("rdxc", "DL1A", "5", 3, 3, "DL");
        is("rdxc", "K1A", "5", 5, 5, "K");

        is("euhfc", "SP4Z", "82", 1, 1, "year 82");
        is("euhfc", "DL1A", "T5", 1, 1, "year 05");
        assert_eq!(of("euhfc", "K1A", "82"), None);

        is("wae", "K1A", "5", 1, 1, "K1");
        is("wae", "UA0A", "5", 1, 1, "UA90");
        is("wae", "OX3LX", "5", 1, 1, "OX");
        assert_eq!(of("wae", "DL1A", "5"), None);
        let k = Contest::built_in("wae");
        assert_eq!([1, 2, 3, 5].map(|b| k.mult_weight(b)), [4, 3, 2, 2]);
        assert!(!k.allows(1_820e3) && k.allows(3_520e3) && !k.allows(7_045e3));

        // What we send: numbers, but a zone in LZ DX and a year in EUHFC.
        for (k, n) in [("sac", true), ("lzdx", false), ("okom", true), ("hadx", true), ("rdxc", true), ("euhfc", false), ("wae", true)] {
            assert_eq!(Contest::built_in(k).numbers(me), n, "{k}");
        }
        assert_eq!(Contest::built_in("lzdx").guess(me, "SQ5TK", me).as_deref(), Some("28"));
        assert_eq!(Field::Year.parse("5"), None);
        assert!(Contest::built_in("hadx").warning().is_some());
    }
}
