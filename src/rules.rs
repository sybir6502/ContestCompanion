//! Contest rules as seen from a European station: what the other side sends,
//! what a contact is worth, what counts as a multiplier.
//!
//! Checked against the published rules on 2026-12-25: CQ WW 2026, ARRL DX
//! 2.0, SP DX 2026, 9A DX 2026, TTC version 20261201_01, DARC XMAS 2026, CQ WPX
//! 2026, IARU HF 1.21. CQ WW IX.12 and 9A DX say that a human must start every change of frequency, every call and every log entry; ARRL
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
    /// DARC Christmas contest, 26 December, 80 and 40 m
    Xmas,
    /// CQ World Wide WPX (prefixes)
    Wpx,
    /// IARU HF World Championship
    Iaru,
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
    /// DOK, the local branch of a DARC member, or NM: no member.
    Dok,
    /// ITU zone, or the society of a headquarters station.
    ZoneOrSociety,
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

/// Members of the IARU that may have a headquarters station, by country
/// (iaru.org, 2026-12-25). Austria is written in both ways.
const SOCIETIES: &[(&str, &str)] = &[
    ("SP", "PZK"), ("DL", "DARC"), ("OE", "OEVSV"), ("OE", "OVSV"), ("ON", "UBA"), ("LZ", "BFRA"), ("VE", "RAC"),
    ("BY", "CRAC"), ("OZ", "EDR"), ("ES", "ERAU"), ("OH", "SRAL"), ("F", "REF"), ("SV", "RAAG"), ("OK", "CRK"),
    ("OK", "CRC"), ("G", "RSGB"), ("HA", "MRASZ"), ("TF", "IRA"), ("EI", "IRTS"), ("4X", "IARC"), ("I", "ARI"),
    ("JA", "JARL"), ("YL", "LRAL"), ("LY", "LRMD"), ("LX", "RL"), ("9H", "MARL"), ("ER", "ARM"), ("HS", "RAST"),
    ("PA", "VERON"), ("ZL", "NZART"), ("LA", "NRRL"), ("CT", "REP"), ("HL", "KARL"), ("YO", "FRR"), ("UA", "SRR"),
    ("UA9", "SRR"), ("YU", "SRS"), ("OM", "SZR"), ("S5", "ZRS"), ("ZS", "SARL"), ("EA", "URE"), ("SM", "SSA"),
    ("HB", "USKA"), ("TA", "TRAC"), ("K", "ARRL"), ("UR", "UARL"), ("YV", "RCV"), ("VK", "WIA"), ("9A", "HRS"),
    ("E7", "ARABIH"), ("PY", "LABRE"), ("LU", "RCA"), ("CE", "RCCH"), ("XE", "FMRE"), ("VU", "ARSI"), ("4L", "NARG"),
    ("EK", "FRRA"), ("UN", "KFRR"), ("EU", "BFRR"), ("Z3", "RSM"), ("4O", "MARP"), ("T7", "ARRSM"), ("HB0", "AFVL"),
    ("C3", "URA"), ("5B", "CARS"), ("BV", "CTARL"), ("VR", "HARTS"), ("YB", "ORARI"), ("9M2", "MARTS"),
    ("9V", "SARTS"), ("CX", "RCU"), ("HK", "LCRA"), ("OA", "RCP"), ("ZP", "RCP"), ("TI", "RCCR"), ("CO", "FRC"),
    ("A4", "ROARS"), ("A6", "EARS"), ("A7", "QARS"), ("9K", "KARS"), ("HZ", "SARS"), ("SU", "ERASD"), ("CN", "ARRAM"),
    ("3V", "ARAT"), ("3A", "ARM"), ("OY", "FRA"), ("Z6", "SHRAK"), ("EX", "ARUKR"), ("JT", "MRSF"), ("DU", "PARA"),
    ("HI", "RCD"), ("ZA", "AARA"),
];

/// Officials of the IARU, and its own station NU1AW.
const OFFICIALS: &[&str] = &["AC", "R1", "R2", "R3", "IARU"];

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
        matches!(self, Field::CqZone | Field::ItuZone | Field::Serial | Field::ZoneOrSociety)
    }

    /// Another one in every contact, or the same all the time.
    pub fn is_serial(self) -> bool {
        self == Field::Serial
    }

    /// Some that are sent, for made-up stations.
    pub fn examples(self) -> &'static [&'static str] {
        match self {
            Field::County => &["ZG", "DU", "ST", "VZ", "OS", "SB"],
            Field::State => &["MA", "NY", "ON", "FL", "TX"],
            Field::Dok => &["D23", "F07", "K44", "S59", "V10", "Z90", "I02", "NM"],
            _ => &["28", "8", "45"],
        }
    }

    /// The question for it.
    pub fn question(self) -> &'static str {
        if self == Field::Dok { "DOK?" } else { "NR?" }
    }

    /// The same as `parse` for what the operator has typed: also what no
    /// list has, a special DOK or a society.
    pub fn typed(self, w: &str) -> Option<String> {
        let free = matches!(self, Field::Dok | Field::ZoneOrSociety) && (2..=8).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_alphanumeric()) && w.bytes().any(|b| b.is_ascii_alphabetic());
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
        let code = |list: &[&str]| list.contains(&w).then(|| w.to_string());
        match self {
            Field::CqZone => zone(40),
            Field::ItuZone => zone(90),
            Field::Serial => number(w).filter(|n| (1..=9999).contains(n)).map(|n| n.to_string()),
            Field::State => code(STATES),
            Field::County => code(COUNTIES),
            Field::Dok => dok(w),
            // UBA would be a number too.
            Field::ZoneOrSociety => (OFFICIALS.contains(&w) || SOCIETIES.iter().any(|s| s.1 == w)).then(|| w.to_string()).or_else(|| zone(90)),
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
            Contest::Ttc | Contest::Wpx => Some(Field::Serial),
            Contest::Xmas => Some(if p.entity == "DL" { Field::Dok } else { Field::Serial }),
            Contest::Iaru => Some(Field::ZoneOrSociety),
            Contest::Ninea if p.entity == "9A" => Some(Field::County),
            Contest::Ninea => Some(Field::ItuZone),
        }
    }

    /// Whether we send a serial number.
    pub fn numbers(self, me: &Place) -> bool {
        match self {
            Contest::Ttc | Contest::Wpx => true,
            Contest::Xmas => me.entity != "DL",
            _ => false,
        }
    }

    /// The exchange, if the country file tells it (a hint, not a reading).
    pub fn guess(self, call: &str, p: &Place) -> Option<String> {
        match self {
            Contest::Iaru if call == "NU1AW" => Some("IARU".into()),
            Contest::Iaru if is_hq(call) => SOCIETIES.iter().find(|s| s.0 == p.entity).map(|s| s.1.to_string()),
            Contest::Iaru => Some(p.itu.to_string()),
            Contest::Cqww => Some(p.cq.to_string()),
            Contest::Ninea if p.entity != "9A" => Some(p.itu.to_string()),
            _ => None,
        }
    }

    /// What `call` at `p` can send, empty if anything goes: no zone its
    /// country does not have. A portable station may, so this calls for a
    /// second reading, not for a refusal.
    pub fn allowed(self, cty: &crate::cty::Cty, call: &str, p: &Place) -> Vec<String> {
        let zones = cty.zones(p).iter();
        match self {
            Contest::Cqww => zones.map(|z| z.0.to_string()).collect(),
            Contest::Ninea if p.entity != "9A" => zones.map(|z| z.1.to_string()).collect(),
            Contest::Iaru if !is_hq(call) => zones.map(|z| z.1.to_string()).chain(OFFICIALS.iter().map(|o| o.to_string())).collect(),
            _ => Vec::new(),
        }
    }

    /// What a contact counts. `exch` is what was received, if anything was.
    pub fn points(self, me: &Place, call: &str, p: &Place, exch: Option<&str>, band: usize, t: f64) -> u32 {
        let low = band <= 2;
        match self {
            Contest::Xmas => 1,
            Contest::Wpx if p.entity == me.entity => 1,
            Contest::Wpx if p.cont != me.cont => if low { 6 } else { 3 },
            Contest::Wpx => (if low { 2 } else { 1 }) * if me.cont == "NA" { 2 } else { 1 },
            Contest::Iaru => match exch.map_or((!is_hq(call)).then_some(p.itu), |x| x.parse().ok()) {
                None => 1, // headquarters and officials
                Some(z) if z == me.itu => 1,
                Some(_) if p.cont == me.cont => 3,
                Some(_) => 5,
            },
            Contest::Cqww if p.entity == me.entity => 0,
            Contest::Cqww if p.cont != me.cont => 3,
            Contest::Cqww if me.cont == "NA" => 2,
            Contest::Cqww => 1,
            Contest::Ttc => 1,
            Contest::Arrldx => if is_wve(p) { 3 } else { 0 },
            Contest::Spdx if p.entity == me.entity => 0,
            Contest::Spdx => if p.cont == "EU" { 1 } else { 3 },
            Contest::Ninea => {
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

    /// Start, in hours UTC, and length in minutes of the short contests.
    fn hours(self) -> Option<(f64, f64)> {
        match self {
            Contest::Ttc => Some((19.5, 60.0)),
            Contest::Xmas => Some((8.5, 150.0)),
            _ => None,
        }
    }

    pub fn length(self) -> Option<f64> {
        self.hours().map(|h| h.1)
    }

    /// Minutes since the start, where that is known.
    pub fn minutes(self, t: f64) -> Option<f64> {
        let (start, long) = self.hours()?;
        let m = (t.rem_euclid(86400.0) - start * 3600.0) / 60.0;
        (0.0..=long + 10.0).contains(&m).then_some(m)
    }

    /// Whether a station that called CQ has to leave the frequency after
    /// the contact.
    pub fn moves_on(self) -> bool {
        self == Contest::Xmas
    }

    /// Whether multipliers count again on every band.
    pub fn mults_per_band(self) -> bool {
        !matches!(self, Contest::Ttc | Contest::Wpx)
    }

    /// Whether a contact on this frequency counts.
    pub fn allows(self, hz: f64) -> bool {
        match self {
            Contest::Ttc => (3_520e3..=3_555e3).contains(&hz) || (7_010e3..=7_040e3).contains(&hz),
            Contest::Xmas => (3_510e3..=3_560e3).contains(&hz) || (7_010e3..=7_040e3).contains(&hz),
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
            Contest::Wpx => m.push(wpx(call)),
            // The rules do not say what a prefix is: taken as in WPX.
            Contest::Xmas => {
                m.push(wpx(call));
                m.extend(exch.filter(|x| p.entity == "DL" && *x != "NM").map(|x| format!("DOK {x}")));
            }
            Contest::Iaru => m.push(match exch {
                Some(x) if x.parse::<u8>().is_err() => format!("HQ {x}"),
                None if is_hq(call) => format!("HQ {}", self.guess(call, p).unwrap_or_else(|| call.to_string())),
                _ => zone(p.itu),
            }),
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
        let can = |k: Contest, call: &str, e: &str| {
            let v = k.allowed(&c, call, p(call));
            v.is_empty() || v.iter().any(|x| x == e)
        };
        let ok = |call: &str, e: &str| can(Contest::Ninea, call, e);
        assert!(ok("UA9CT", "34") && ok("UA9CT", "30") && !ok("UA9CT", "1") && !ok("DL1A", "8") && ok("9A1A", "ZG"));
        assert!(can(Contest::Cqww, "W1AW", "3") && !can(Contest::Cqww, "W1AW", "14"));
        assert!(can(Contest::Iaru, "SP4Z", "28") && can(Contest::Iaru, "SP4Z", "R1") && !can(Contest::Iaru, "SP4Z", "29") && can(Contest::Iaru, "SN0HQ", "PZK"));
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
        let pts = |k: Contest, s: &str, b: usize, t: f64| k.points(me, s, at(s), None, b, t);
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
        let k = Contest::Xmas;
        assert_eq!((k.field(me, at("DL1A")), k.field(me, at("SP4Z"))), (Some(Field::Dok), Some(Field::Serial)));
        assert!(k.numbers(me) && !k.numbers(at("DL1A")) && Contest::Wpx.numbers(me) && !Contest::Iaru.numbers(me));
        assert_eq!(k.mults("DL1A", at("DL1A"), Some("D23")), ["DL1", "DOK D23"]);
        assert_eq!(k.mults("DL1A", at("DL1A"), Some("NM")), ["DL1"]);
        assert_eq!(k.mults("SP4Z", at("SP4Z"), Some("17")), ["SP4"]);
        assert!(k.allows(3_510e3) && !k.allows(3_561e3) && k.allows(7_040e3) && !k.allows(7_005e3) && !k.allows(14_020e3));
        // 2026-12-26 08:30 UTC.
        assert_eq!((k.minutes(1_798_273_800.0), k.minutes(1_798_273_799.0)), (Some(0.0), None));

        let pts = |k: Contest, s: &str, x: Option<&str>, b: usize| k.points(me, s, at(s), x, b, 0.0);
        let w = Contest::Wpx;
        assert_eq!([pts(w, "SP4Z", None, 2), pts(w, "SP4Z", None, 3)], [1, 1]);
        assert_eq!([pts(w, "DL1A", None, 2), pts(w, "DL1A", None, 3)], [2, 1]);
        assert_eq!([pts(w, "K1A", None, 2), pts(w, "K1A", None, 3)], [6, 3]);
        assert!(!w.mults_per_band());

        let i = Contest::Iaru;
        assert_eq!([pts(i, "SP4Z", Some("28"), 2), pts(i, "DL1A", None, 2), pts(i, "UA1A", Some("29"), 2), pts(i, "K1A", Some("8"), 2)], [1, 1, 3, 5]);
        assert_eq!([pts(i, "K1A", Some("ARRL"), 2), pts(i, "DA0HQ", None, 2), pts(i, "K1A", Some("AC"), 2)], [1, 1, 1]);
        assert_eq!(i.guess("SN0HQ", at("SN0HQ")).as_deref(), Some("PZK"));
        assert_eq!(i.guess("SP4Z", at("SP4Z")).as_deref(), Some("28"));
        assert_eq!(i.mults("DA0HQ", at("DA0HQ"), None), ["HQ DARC"]);
        assert_eq!(i.mults("DA0HQ", at("DA0HQ"), Some("DARC")), ["HQ DARC"]);
        assert_eq!(i.mults("K1A", at("K1A"), None), ["zone 8"]);
        let f = Field::ZoneOrSociety;
        assert_eq!([f.parse("UBA"), f.parse("R1"), f.parse("2N"), f.parse("XYZ")], [Some("UBA".into()), Some("R1".into()), Some("29".into()), None]);
    }
}
