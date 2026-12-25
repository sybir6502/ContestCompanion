//! Callsigns: recognising them, the call database, and taking apart words
//! sent without gaps. (From the skimmer's `spots.rs`.)

use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

/// Known callsigns (Super Check Partial, MASTER.SCP). When loaded, a call
/// that is not in it needs more readings before it is spotted.
static SCP: OnceLock<HashSet<String>> = OnceLock::new();

/// Load a MASTER.SCP file (one call per line; `#` and `!` lines skipped).
/// Returns the number of calls. Only the first call in a process takes effect.
pub fn load_scp(path: &std::path::Path) -> std::io::Result<usize> {
    let text = std::fs::read_to_string(path)?;
    let set: HashSet<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('!'))
        .map(|l| l.to_ascii_uppercase())
        .collect();
    let n = set.len();
    let _ = SCP.set(set);
    Ok(n)
}

/// Some(true/false) if a call database is loaded, None otherwise.
pub fn scp_known(call: &str) -> Option<bool> {
    let scp = SCP.get()?;
    let base = call.split('/').max_by_key(|p| p.len()).unwrap_or(call);
    Some(scp.contains(base))
}

/// All calls of the database, in order.
pub fn scp_all() -> Vec<&'static str> {
    let mut v: Vec<&str> = SCP.get().into_iter().flatten().map(|c| c.as_ref()).collect();
    v.sort_unstable();
    v
}

fn call_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([A-Z]{1,2}|[0-9][A-Z]{1,2}|[A-Z][0-9])[0-9]{1,2}[A-Z]{1,4}$").unwrap()
    })
}

/// Returns the normalized callsign if `tok` looks like an amateur callsign
/// (optionally with /P, /M, /QRP, /digit or a prefix like SP/).
pub fn as_callsign(tok: &str) -> Option<String> {
    let tok = tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/');
    if tok.len() < 3 || tok.len() > 12 {
        return None;
    }
    let parts: Vec<&str> = tok.split('/').collect();
    if parts.len() > 3 || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let base = parts.iter().max_by_key(|p| p.len())?;
    if !call_re().is_match(base) {
        return None;
    }
    // A contest report run into a callsign ("5NN3T") is not a callsign.
    if base.starts_with("5NN") {
        return None;
    }
    // A Maidenhead locator (beacons and VHF exchanges send them: KO01KX)
    // looks like a callsign; only one in the call database is taken as such.
    if parts.len() == 1 && is_locator(tok) && scp_known(tok) != Some(true) {
        return None;
    }
    Some(tok.to_string())
}

/// Six-character Maidenhead locator: field AA-RR, square 00-99, subsquare AA-XX.
fn is_locator(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 6
        && b[..2].iter().all(|c| (b'A'..=b'R').contains(c))
        && b[2..4].iter().all(u8::is_ascii_digit)
        && b[4..].iter().all(|c| (b'A'..=b'X').contains(c))
}

/// Words longer than this are split only when all of it makes sense
/// (`split_run`): in a long run of noise a callsign turns up by chance.
const MAX_LOOSE: usize = 20;

/// Words that a fast sender often runs into the callsign next to them.
const GLUE_WORDS: &[&str] = &["TEST", "QRZ", "5NN", "CQ", "DE", "TU", "PSE"];

/// Words a run without spaces is made of, besides callsigns.
const RUN_WORDS: &[&str] = &["TEST", "QRZ", "PSE", "CQ", "DE", "DX", "TU", "UP", "KN", "AR", "SK", "K"];

/// `s` split into `RUN_WORDS` from the start; `None` if anything is left over.
fn run_words(s: &str) -> Option<Vec<String>> {
    if s.is_empty() {
        return Some(Vec::new());
    }
    RUN_WORDS.iter().find_map(|w| {
        let mut rest = run_words(s.strip_prefix(w)?)?;
        rest.insert(0, w.to_string());
        Some(rest)
    })
}

/// The text between callsigns in a run: known words, or known words at the
/// ends with misread characters left between them.
fn run_gap(s: &str) -> Vec<String> {
    if let Some(v) = run_words(s) {
        return v;
    }
    if as_callsign(s).is_some() {
        return vec![s.to_string()];
    }
    // The longest known tail ("..DE" before a call; a lone K is more likely
    // the end of a misread call), then the longest head.
    let tail = (1..s.len()).find(|&i| &s[i..] != "K" && run_words(&s[i..]).is_some()).unwrap_or(s.len());
    let head = (1..tail).rev().find(|&i| run_words(&s[..i]).is_some()).unwrap_or(0);
    let mut v = run_words(&s[..head]).unwrap_or_default();
    v.push(s[head..tail].to_string());
    v.extend(run_words(&s[tail..]).unwrap_or_default());
    v
}

/// Clicks are read as runs of dots, which repeat like a call ("5H5H5H5H").
/// Real calls of dots alone exist (S55HI): they count in the call database
/// or in a run with CQ or DE.
fn only_dots(call: &str) -> bool {
    call.bytes().all(|c| b"EISH5".contains(&c)) && scp_known(call) != Some(true)
}

/// Split a run without word spaces: a callsign sent at least twice in it
/// ("DESQ5TKSQ5TKPSEK"), or once with nothing but known words around it.
/// `None` if there is no such callsign and the run is not all known words.
fn split_run(w: &str) -> Option<Vec<String>> {
    if !w.is_ascii() {
        return None;
    }
    if let Some(v) = run_words(w) {
        return (v.len() > 1).then_some(v);
    }
    // The repeated callsign that covers most of the run: SQ5TK rather than
    // its part Q5TK or the shifted Q5TKS.
    let known = |s: &str| s.is_empty() || run_words(s).is_some();
    let clicks = !["CQ", "DE", "TEST", "QRZ"].iter().any(|k| w.contains(k));
    let mut best: Option<((usize, bool), &str)> = None;
    for len in 4..=12.min(w.len() / 2) {
        for i in 0..=w.len() - len {
            let call = &w[i..i + len];
            if w.find(call) != Some(i) || as_callsign(call).as_deref() != Some(call) || (clicks && only_dots(call)) {
                continue;
            }
            let n = w.matches(call).count();
            if n < 2 {
                continue;
            }
            let last = w.rfind(call).unwrap_or(i) + len;
            let rank = (n * len, known(&w[..i]) && known(&w[last..]));
            if best.is_none_or(|b| rank > b.0) {
                best = Some((rank, call));
            }
        }
    }
    if let Some((_, call)) = best {
        let mut out = Vec::new();
        for (k, gap) in w.split(call).enumerate() {
            if k > 0 {
                out.push(call.to_string());
            }
            if !gap.is_empty() {
                out.extend(run_gap(gap));
            }
        }
        return Some(out);
    }
    // One callsign: only known words before and after it, some of them
    // before. Of several readings the one in the call database, then one
    // without a four-letter suffix (SP5DNA K, not SP5DNAK), then the longest.
    let long_suffix = |c: &str| c.len() - c.rfind(|x: char| x.is_ascii_digit()).map_or(0, |p| p + 1) > 3;
    let mut one: Option<((bool, bool, usize), Vec<String>)> = None;
    for len in 4..=12.min(w.len()) {
        for i in 1..=w.len() - len {
            let call = &w[i..i + len];
            if as_callsign(call).as_deref() != Some(call) {
                continue;
            }
            let (Some(mut v), Some(after)) = (run_words(&w[..i]), run_words(&w[i + len..])) else { continue };
            let rank = (scp_known(call) == Some(true), !long_suffix(call), len);
            if one.as_ref().is_none_or(|o| rank > o.0) {
                v.push(call.to_string());
                v.extend(after);
                one = Some((rank, v));
            }
        }
    }
    one.map(|o| o.1)
}

/// Split a word that is not a callsign at the common words inside it, when
/// that yields a callsign: "CQRZ9LR" -> CQ RZ9LR, "NQDEOH2CIP" -> NQ DE OH2CIP,
/// "TESTIT9JYI" -> TEST IT9JYI. Other words are returned unchanged.
pub fn split_glued(w: &str) -> Vec<String> {
    if w.len() < 4 || as_callsign(w).is_some() {
        return vec![w.to_string()];
    }
    if let Some(v) = split_run(w) {
        return v;
    }
    if w.len() > MAX_LOOSE {
        return vec![w.to_string()];
    }
    for g in GLUE_WORDS {
        let mut from = 0;
        while let Some(p) = w[from..].find(g).map(|p| p + from) {
            let (a, b) = (&w[..p], &w[p + g.len()..]);
            let mut parts: Vec<String> = Vec::new();
            if !a.is_empty() {
                parts.extend(split_glued(a));
            }
            parts.push(g.to_string());
            if !b.is_empty() {
                parts.extend(split_glued(b));
            }
            if parts.iter().any(|x| as_callsign(x).is_some()) {
                return parts;
            }
            from = p + 1;
        }
    }
    vec![w.to_string()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callsigns() {
        for c in ["SP5ABC", "W1AW", "9A1A", "4X6TT", "3DA0RU", "E73A", "2E0ABC", "SP/DL1XYZ", "OK1RR/P"] {
            assert!(as_callsign(c).is_some(), "{c}");
        }
        for c in ["5NN", "73", "TU", "CQ", "TEST", "599", "ABC", "1234", "KO01KX", "JO90AB"] {
            assert!(as_callsign(c).is_none(), "{c}");
        }
    }

    #[test]
    fn glued_words() {
        assert_eq!(split_glued("CQRZ9LR"), ["CQ", "RZ9LR"]);
        assert_eq!(split_glued("DESQ5TKSQ5TKPSEK"), ["DE", "SQ5TK", "SQ5TK", "PSE", "K"]);
        assert_eq!(split_glued("QRM"), ["QRM"]);
    }
}
