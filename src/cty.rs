//! Country file (`cty.dat` from country-files.com, by AD1C): DXCC entity,
//! continent and zones of a callsign.

use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// Main prefix of the entity ("SP", "IT9").
    pub entity: String,
    /// On the WAE list only, not a DXCC entity of its own (IT9, GM/s, ...).
    pub wae_only: bool,
    pub cont: String,
    pub cq: u8,
    pub itu: u8,
}

impl Place {
    /// The entity as DXCC counts it.
    pub fn dxcc(&self) -> &str {
        if !self.wae_only {
            return &self.entity;
        }
        match self.entity.as_str() {
            "IT9" | "IG9" => "I",
            "GM/S" => "GM",
            "JW/B" => "JW",
            "TA1" => "TA",
            "4U1V" => "OE",
            e => e,
        }
    }
}

#[derive(Default)]
pub struct Cty {
    prefixes: HashMap<String, Place>,
    exact: HashMap<String, Place>,
    longest: usize,
    /// CQ and ITU zones each entity has.
    zones: HashMap<String, Vec<(u8, u8)>>,
}

/// `4U1V(15)[28]<48.2/-16.3>{EU}~-1~` split into the prefix and its overrides.
fn alias(s: &str, base: &Place) -> (String, Place) {
    let mut p = base.clone();
    let end = s.find(['(', '[', '<', '{', '~']).unwrap_or(s.len());
    let part = |a: char, b: char| {
        let i = s.find(a)? + 1;
        Some(&s[i..i + s[i..].find(b)?])
    };
    if let Some(z) = part('(', ')').and_then(|z| z.parse().ok()) {
        p.cq = z;
    }
    if let Some(z) = part('[', ']').and_then(|z| z.parse().ok()) {
        p.itu = z;
    }
    if let Some(c) = part('{', '}') {
        p.cont = c.to_string();
    }
    (s[..end].to_string(), p)
}

/// The part of a call that says where the station is: the shorter one of
/// DL/SQ5TK and SQ5TK/DL, leaving out /P, /3, /QRP and the like.
pub fn where_it_is<'a>(parts: &[&'a str]) -> &'a str {
    let real = parts.iter().enumerate().filter(|(i, p)| *i == 0 || !(p.len() == 1 || matches!(**p, "QRP" | "QRPP" | "LH" | "LGT" | "MM" | "AM")));
    real.map(|(_, p)| *p).min_by_key(|p| p.len()).unwrap_or("")
}

impl Cty {
    pub fn load(path: &Path) -> anyhow::Result<Cty> {
        use anyhow::Context;
        let c = Cty::parse(&std::fs::read_to_string(path).with_context(|| path.display().to_string())?);
        anyhow::ensure!(!c.prefixes.is_empty(), "{}: no countries in it", path.display());
        Ok(c)
    }

    pub fn parse(text: &str) -> Cty {
        let mut c = Cty::default();
        for rec in text.split(';') {
            // Name: CQ: ITU: continent: lat: long: UTC offset: prefix: aliases
            let f: Vec<&str> = rec.splitn(9, ':').map(str::trim).collect();
            if f.len() < 9 {
                continue;
            }
            let (Ok(cq), Ok(itu)) = (f[1].parse(), f[2].parse()) else { continue };
            let entity = f[7].trim_start_matches('*').to_uppercase();
            let base = Place { entity, wae_only: f[7].starts_with('*'), cont: f[3].to_string(), cq, itu };
            for a in f[8].split(',').map(str::trim).filter(|a| !a.is_empty()) {
                let (exact, a) = a.strip_prefix('=').map_or((false, a), |a| (true, a));
                let (name, place) = alias(a, &base);
                c.zones.entry(place.entity.clone()).or_default().push((place.cq, place.itu));
                if exact {
                    c.exact.insert(name, place);
                } else {
                    c.longest = c.longest.max(name.len());
                    c.prefixes.insert(name, place);
                }
            }
        }
        c
    }

    /// Zones of the whole country of `p`: (CQ, ITU).
    pub fn zones(&self, p: &Place) -> &[(u8, u8)] {
        self.zones.get(&p.entity).map_or(&[], |z| z)
    }

    /// Whether there is a country with this main prefix.
    pub fn has(&self, entity: &str) -> bool {
        self.zones.contains_key(entity)
    }

    fn by_prefix(&self, s: &str) -> Option<&Place> {
        (1..=s.len().min(self.longest)).rev().find_map(|n| self.prefixes.get(s.get(..n)?))
    }

    pub fn lookup(&self, call: &str) -> Option<&Place> {
        let call = call.to_uppercase();
        if let Some(p) = self.exact.get(&call) {
            return Some(p);
        }
        let parts: Vec<&str> = call.split('/').filter(|p| !p.is_empty()).collect();
        // On a ship or in the air: no country.
        if parts.len() > 1 && parts[1..].iter().any(|p| matches!(*p, "MM" | "AM")) {
            return None;
        }
        let s = Some(where_it_is(&parts)).filter(|s| !s.is_empty())?;
        // KG4 with two letters after it is Guantanamo, any other KG4 the USA.
        if s.starts_with("KG4") && s.len() != 5 && s.len() > 3 {
            return self.prefixes.get("K");
        }
        self.by_prefix(s)
    }
}

#[cfg(test)]
pub(crate) const SAMPLE: &str = "\
Croatia: 15: 28: EU: 45.18: -15.30: -1.0: 9A:\n    9A;\n\
Poland: 15: 28: EU: 52.28: -18.67: -1.0: SP:\n    3Z,HF,SN,SO,SP,SQ,SR;\n\
Fed. Rep. of Germany: 14: 28: EU: 51.0: -10.0: -1.0: DL:\n    DA,DB,DC,DD,DE,DF,DG,DH,DJ,DK,DL,DM,DR;\n\
Italy: 15: 28: EU: 42.82: -12.58: -1.0: I:\n    I,=II0GDF/7;\n\
Sicily: 15: 28: EU: 37.50: -14.0: -1.0: *IT9:\n    IT9,IT;\n\
European Russia: 16: 29: EU: 53.65: -41.37: -4.0: UA:\n    R,U,UA,R1N[19],UA9F(17)[30],=RT9T(16)[29];\n\
Asiatic Russia: 17: 30: AS: 55.88: -84.08: -7.0: UA9:\n    R9,UA9,UA0(19)[34];\n\
Japan: 25: 45: AS: 36.40: -138.38: -9.0: JA:\n    JA,JH;\n\
United States: 5: 8: NA: 37.60: 91.87: 5.0: K:\n    K,N,W,AA,K6(3)[6],W6(3)[6];\n\
Canada: 5: 9: NA: 44.35: 78.75: 5.0: VE:\n    VA,VE;\n\
Guantanamo Bay: 8: 11: NA: 20.0: 75.0: 5.0: KG4:\n    KG4;\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_place_of_a_call() {
        let c = Cty::parse(SAMPLE);
        let at = |s: &str| c.lookup(s).map(|p| (p.entity.clone(), p.cq, p.itu));
        let is = |s: &str, e: &str, cq, itu| assert_eq!(at(s), Some((e.to_string(), cq, itu)), "{s}");
        is("SQ5TK", "SP", 15, 28);
        is("DL/SQ5TK", "DL", 14, 28);
        is("SQ5TK/P", "SP", 15, 28);
        is("SQ5TK/9A", "9A", 15, 28);
        is("UA9FAR", "UA", 17, 30);
        is("RT9T", "UA", 16, 29);
        is("UA9OA", "UA9", 17, 30);
        is("W6XX", "K", 3, 6);
        is("KG4AB", "KG4", 8, 11);
        is("KG4ABC", "K", 5, 8);
        assert_eq!(at("SQ5TK/MM"), None);
        assert_eq!(at("QQ1A"), None);
        assert_eq!(c.lookup("IT9ABC").unwrap().dxcc(), "I");
    }
}
