//! Contest rules as seen from a European station: what the other side sends,
//! what a contact is worth, what counts as a multiplier.
//!
//! Checked against the published rules on 2026-12-25: CQ WW 2026, ARRL DX
//! 2.0, SP DX 2026, 9A DX 2026, TTC version 20261201_01. CQ WW IX.12 and 9A DX say that a human must
//! start every change of frequency, every call and every log entry; ARRL
//! asks for "contemporaneous direct initiation by both operators". Nothing
//! in this program does any of these by itself.

use crate::cty::Place;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Contest {
    /// CQ World Wide DX
    Cqww,
    /// ARRL International DX (we work W/VE only)
    Arrldx,
    /// SP DX, from the Polish side
    Spdx,
    /// 9A DX (Croatian DX)
    Ninea,
    /// Tuesday's Telegraphy Contest of the SP CW Club, weekly
    Ttc,
}

/// What follows the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    CqZone,
    ItuZone,
    Serial,
    /// US state or Canadian province.
    State,
    /// Croatian county, by car registration code.
    County,
}

const STATES: &[&str] = &[
    "AL", "AR", "AZ", "CA", "CO", "CT", "DC", "DE", "FL", "GA", "IA", "ID", "IL", "IN", "KS", "KY", "LA", "MA", "MD",
    "ME", "MI", "MN", "MO", "MS", "MT", "NC", "ND", "NE", "NH", "NJ", "NM", "NV", "NY", "OH", "OK", "OR", "PA", "RI",
    "SC", "SD", "TN", "TX", "UT", "VA", "VT", "WA", "WI", "WV", "WY", "AB", "BC", "LB", "MB", "NB", "NF", "NL", "NS",
    "NT", "NU", "ON", "PE", "QC", "SK", "YT",
];

const COUNTIES: &[&str] = &[
    "BJ", "BM", "CK", "DA", "DE", "DJ", "DU", "GS", "IM", "KA", "KC", "KR", "KT", "KZ", "MA", "NA", "NG", "OG", "OS",
    "PU", "PZ", "RI", "SB", "SI", "SK", "SL", "ST", "VK", "VT", "VU", "VZ", "ZD", "ZG", "ZU",
];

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
        matches!(self, Field::CqZone | Field::ItuZone | Field::Serial)
    }

    /// `w` in the form it is logged in, if it can be this field.
    pub fn parse(self, w: &str) -> Option<String> {
        let zone = |max| number(w).filter(|n| w.len() <= 2 && (1..=max).contains(n)).map(|n| n.to_string());
        let code = |list: &[&str]| list.contains(&w).then(|| w.to_string());
        match self {
            Field::CqZone => zone(40),
            Field::ItuZone => zone(90),
            Field::Serial => number(w).filter(|n| (1..=9999).contains(n)).map(|n| n.to_string()),
            Field::State => code(STATES),
            Field::County => code(COUNTIES),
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

fn is_wve(p: &Place) -> bool {
    matches!(p.entity.as_str(), "K" | "VE")
}

impl Contest {
    /// What a station at `p` sends after the report; `None` if a contact
    /// with it does not count.
    pub fn field(self, me: &Place, p: &Place) -> Option<Field> {
        match self {
            Contest::Cqww => Some(Field::CqZone),
            Contest::Arrldx => is_wve(p).then_some(Field::State),
            Contest::Spdx => (p.entity != me.entity).then_some(Field::Serial),
            Contest::Ttc => Some(Field::Serial),
            Contest::Ninea if p.entity == "9A" => Some(Field::County),
            Contest::Ninea => Some(Field::ItuZone),
        }
    }

    /// The exchange, if the country file tells it (a hint, not a reading).
    pub fn guess(self, p: &Place) -> Option<String> {
        match self {
            Contest::Cqww => Some(p.cq.to_string()),
            Contest::Ninea if p.entity != "9A" => Some(p.itu.to_string()),
            _ => None,
        }
    }

    /// Whether a station at `p` can send `exch`: no zone its country does not
    /// have. A portable station may, so this calls for a second reading, not
    /// for a refusal.
    pub fn plausible(self, cty: &crate::cty::Cty, p: &Place, exch: &str) -> bool {
        let is = |z: u8| z.to_string() == exch;
        match self {
            Contest::Cqww => cty.zones(p).iter().any(|z| is(z.0)),
            Contest::Ninea if p.entity != "9A" => cty.zones(p).iter().any(|z| is(z.1)),
            _ => true,
        }
    }

    pub fn points(self, me: &Place, p: &Place, band: usize, t: f64) -> u32 {
        match self {
            Contest::Cqww if p.entity == me.entity => 0,
            Contest::Cqww if p.cont != me.cont => 3,
            Contest::Cqww if me.cont == "NA" => 2,
            Contest::Cqww => 1,
            Contest::Ttc => 1,
            Contest::Arrldx => if is_wve(p) { 3 } else { 0 },
            Contest::Spdx if p.entity == me.entity => 0,
            Contest::Spdx => if p.cont == "EU" { 1 } else { 3 },
            Contest::Ninea => {
                let low = band <= 2;
                let n = match () {
                    _ if p.entity == "9A" => if low { 10 } else { 6 },
                    _ if p.cont != me.cont => if low { 6 } else { 3 },
                    _ => if low { 2 } else { 1 },
                };
                // 2300 UTC Saturday to 0500 UTC Sunday: two points more.
                // (1970-01-01 was a Thursday.)
                let hour = (t / 3600.0) as i64;
                let (day, h) = ((hour / 24 + 4) % 7, hour % 24);
                n + if (day == 6 && h == 23) || (day == 0 && h < 5) { 2 } else { 0 }
            }
        }
    }

    /// Part of the contest in which a station counts once per band: a TTC
    /// round has four quarters of an hour, other contests are one piece.
    pub fn stage(self, t: f64) -> i64 {
        if self == Contest::Ttc { (t / 900.0) as i64 } else { 0 }
    }

    /// Minutes since the start, where that is known: TTC, 1930 UTC.
    pub fn minutes(self, t: f64) -> Option<f64> {
        let m = (t.rem_euclid(86400.0) - 19.5 * 3600.0) / 60.0;
        (self == Contest::Ttc && (0.0..=70.0).contains(&m)).then_some(m)
    }

    /// Whether multipliers count again on every band.
    pub fn mults_per_band(self) -> bool {
        self != Contest::Ttc
    }

    /// Whether a contact on this frequency counts.
    pub fn allows(self, hz: f64) -> bool {
        match self {
            Contest::Ttc => (3_520e3..=3_555e3).contains(&hz) || (7_010e3..=7_040e3).contains(&hz),
            _ => band(hz).is_some(),
        }
    }

    /// Multipliers of a contact. `exch` is what was received or is expected;
    /// without it only those the callsign tells.
    pub fn mults(self, call: &str, p: &Place, exch: Option<&str>) -> Vec<String> {
        let mut m = Vec::new();
        let zone = |z: u8| format!("zone {}", exch.map_or_else(|| z.to_string(), str::to_string));
        match self {
            Contest::Cqww => {
                m.push(zone(p.cq));
                m.push(p.entity.clone());
            }
            Contest::Ttc => m.push(call.to_string()),
            Contest::Arrldx => m.extend(exch.map(str::to_string)),
            Contest::Spdx => m.push(p.dxcc().to_string()),
            Contest::Ninea => {
                m.push(p.entity.clone());
                if p.entity == "9A" {
                    m.extend(exch.map(|e| format!("county {e}")));
                } else {
                    m.push(zone(p.itu));
                }
            }
        }
        m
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
        let ok = |call: &str, e: &str| Contest::Ninea.plausible(&c, p(call), e);
        assert!(ok("UA9CT", "34") && ok("UA9CT", "30") && !ok("UA9CT", "1") && !ok("DL1A", "8") && ok("9A1A", "ZG"));
        assert!(Contest::Cqww.plausible(&c, p("W1AW"), "3") && !Contest::Cqww.plausible(&c, p("W1AW"), "14"));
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
        assert_eq!(Field::County.parse("ZG").as_deref(), Some("ZG"));
        assert_eq!(Field::State.parse("ZG"), None);
    }

    #[test]
    fn points_and_multipliers() {
        let c = Cty::parse(SAMPLE);
        let at = |s: &str| c.lookup(s).unwrap();
        let me = at("SQ5TK");
        let sat = 1_797_688_876.0; // 2026-12-19 14:01 UTC, Saturday
        let pts = |k: Contest, s: &str, b: usize, t: f64| k.points(me, at(s), b, t);
        assert_eq!(pts(Contest::Cqww, "SP4Z", 2, sat), 0);
        assert_eq!(pts(Contest::Cqww, "DL1A", 2, sat), 1);
        assert_eq!(pts(Contest::Cqww, "JA1A", 2, sat), 3);
        assert_eq!(pts(Contest::Spdx, "SP4Z", 2, sat), 0);
        assert_eq!(pts(Contest::Spdx, "K1A", 2, sat), 3);
        assert_eq!(pts(Contest::Arrldx, "DL1A", 2, sat), 0);
        assert_eq!(pts(Contest::Ninea, "9A1A", 2, sat), 10);
        assert_eq!(pts(Contest::Ninea, "9A1A", 3, sat), 6);
        assert_eq!(pts(Contest::Ninea, "SP4Z", 2, sat), 2);
        assert_eq!(pts(Contest::Ninea, "SP4Z", 2, sat + 9.0 * 3600.0), 4); // 23:01 Saturday
        assert_eq!(pts(Contest::Ninea, "SP4Z", 2, sat + 15.0 * 3600.0), 2); // 05:01 Sunday
        assert_eq!(Contest::Cqww.mults("DL1A", at("DL1A"), Some("14")), ["zone 14", "DL"]);
        assert_eq!(Contest::Spdx.mults("IT9A", at("IT9A"), Some("33")), ["I"]);
        assert_eq!(Contest::Ninea.mults("9A1A", at("9A1A"), Some("ZG")), ["9A", "county ZG"]);
        assert_eq!(Contest::Ninea.field(me, at("9A1A")), Some(Field::County));
        assert_eq!(Contest::Arrldx.field(me, at("DL1A")), None);
        assert_eq!(band(7_030_000.0), Some(2));
        assert_eq!(band(10_110_000.0), None);
        assert!(Contest::Ttc.allows(3_530e3) && !Contest::Ttc.allows(3_560e3) && !Contest::Ttc.allows(14_020e3));
    }
}
