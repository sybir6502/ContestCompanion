//! Serial numbers. Nothing in the country file tells whether 047 was read
//! right, but the station's earlier numbers do: after 046 comes 047 or a
//! little more. So every number a station can have now gets a probability,
//! from what was overheard before and from how well it fits what was read,
//! element by element of the Morse code.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

pub const MORSE: &[(char, &str)] = &[
    ('A', ".-"), ('B', "-..."), ('C', "-.-."), ('D', "-.."), ('E', "."), ('F', "..-."), ('G', "--."), ('H', "...."),
    ('I', ".."), ('J', ".---"), ('K', "-.-"), ('L', ".-.."), ('M', "--"), ('N', "-."), ('O', "---"), ('P', ".--."),
    ('Q', "--.-"), ('R', ".-."), ('S', "..."), ('T', "-"), ('U', "..-"), ('V', "...-"), ('W', ".--"), ('X', "-..-"),
    ('Y', "-.--"), ('Z', "--.."), ('0', "-----"), ('1', ".----"), ('2', "..---"), ('3', "...--"), ('4', "....-"),
    ('5', "....."), ('6', "-...."), ('7', "--..."), ('8', "---.."), ('9', "----."), ('?', "..--.."),
];

/// Contacts per minute a station may be making.
const RATES: [f64; 5] = [0.2, 0.6, 1.2, 2.0, 3.2];

/// Share of digits read wrong at this signal, from 2484 zones in the
/// recording of 2026-12-19: about 92% of them were read right above 25 dB,
/// 75% from 12 to 25 dB. Digits fare worse than calls (28 is read as 2N, 2O,
/// 08).
pub fn error_rate(snr_db: f32) -> f64 {
    match snr_db {
        s if s > 25.0 => 0.03,
        s if s > 12.0 => 0.10,
        _ => 0.25,
    }
}

/// Share of digits missing altogether.
pub const LOST: f64 = 0.012;

/// Morse elements of words: '|' between characters, ' ' between words.
fn elements(words: &[&str]) -> Vec<u8> {
    let word = |w: &str| w.chars().filter_map(|c| MORSE.iter().find(|m| m.0 == c)).map(|m| m.1).collect::<Vec<_>>().join("|");
    words.iter().map(|w| word(w)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").into_bytes()
}

/// Key down from, to, in dots.
pub fn keying(text: &str) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut t = 0;
    for c in elements(&text.split(' ').collect::<Vec<_>>()) {
        // A gap of one dot follows every element; between characters it is
        // two longer, between words six.
        match c {
            b'|' => t += 2,
            b' ' => t += 6,
            _ => {
                let n = if c == b'-' { 3 } else { 1 };
                v.push((t, t + n));
                t += n + 1;
            }
        }
    }
    v
}

/// How long it takes to send, in dots.
pub fn length(text: &str) -> usize {
    keying(text).last().map_or(0, |m| m.1)
}

/// The ways to send a number, with their shares: zeros in front or not, and
/// cut digits.
fn forms(n: u32, pad: bool) -> Vec<(String, f64)> {
    let mut v = if pad && n < 100 { vec![(format!("{n:03}"), 0.8), (n.to_string(), 0.2)] } else { vec![(n.to_string(), 1.0)] };
    for (d, cuts) in [('0', &[('0', 0.4), ('T', 0.55), ('O', 0.05)][..]), ('9', &[('9', 0.5), ('N', 0.5)]), ('1', &[('1', 0.88), ('A', 0.12)])] {
        v = v
            .into_iter()
            .flat_map(|(s, p)| {
                // All of them alike, or seldom "T1A".
                let at: Vec<usize> = s.match_indices(d).map(|m| m.0).collect();
                let ways = cuts.len().pow(at.len() as u32);
                (0..ways).map(move |w| {
                    let mut t = s.clone();
                    let (mut q, mut first, mut alike) = (1.0, None, true);
                    for (k, &i) in at.iter().enumerate() {
                        let c = w / cuts.len().pow(k as u32) % cuts.len();
                        t.replace_range(i..=i, &cuts[c].0.to_string());
                        q *= cuts[c].1;
                        alike &= *first.get_or_insert(c) == c;
                    }
                    let same = first.map_or(1.0, |c| cuts[c].1);
                    (t, p * if at.len() < 2 { q } else { 0.15 * q + if alike { 0.85 * same } else { 0.0 } })
                })
            })
            .collect();
    }
    v
}

/// The same as elements, sent once, twice or three times: these are needed
/// all the time.
fn sent_forms(n: u32, pad: bool) -> Vec<(Vec<u8>, f64)> {
    let times = [(1, 0.6), (2, 0.33), (3, 0.07)];
    forms(n, pad).iter().flat_map(|(s, p)| times.map(|(k, q)| (elements(&vec![s.as_str(); k]), p * q))).collect()
}
/// The largest stations of a 48-hour contest come near this.
const MAX: usize = 6000;
/// Up to here everything is worked out exactly.
const LARGE: usize = 700;
static SENT: LazyLock<Vec<Vec<(Vec<u8>, f64)>>> = LazyLock::new(|| (0..=MAX as u32).map(|n| sent_forms(n, true)).collect());

/// Probability that `sent` is read as `heard`, all ways of it together.
fn pair(sent: &[u8], heard: &[u8], err: f64) -> f64 {
    let e = err.max(0.01);
    let gap = |c: u8| c == b'|' || c == b' ';
    let same = |a: u8, b: u8| match (a, b) {
        _ if a == b => if gap(a) { 0.95 } else { 1.0 - e / 5.0 },
        _ if gap(a) && gap(b) => 0.03,
        _ if gap(a) || gap(b) => e / 100.0,
        _ => e / 12.0,
    };
    let lost = |a: u8| if a == b' ' { 0.02 } else { e / 12.0 };
    let extra = |b: u8| match b {
        b' ' => 0.01,
        b'|' => e / 12.0,
        _ => e / 30.0,
    };
    let mut row = vec![0.0; heard.len() + 1];
    row[0] = 1.0;
    for j in 0..heard.len() {
        row[j + 1] = row[j] * extra(heard[j]);
    }
    // Where a whole character can be missing from: the beginning, for the
    // first one with the gap after it, or the gap before any other.
    let mut from = row.clone();
    let mut first = true;
    for (i, &a) in sent.iter().enumerate() {
        let before = gap(a).then(|| row.clone());
        let mut diag = row[0];
        row[0] *= lost(a);
        for j in 0..heard.len() {
            let v = diag * same(a, heard[j]) + row[j + 1] * lost(a) + row[j] * extra(heard[j]);
            diag = std::mem::replace(&mut row[j + 1], v);
        }
        if if first { gap(a) } else { sent.get(i + 1).is_none_or(|n| gap(*n)) && !gap(a) } {
            row.iter_mut().zip(&from).for_each(|(r, f)| *r += LOST * f);
        }
        if let Some(b) = before {
            (from, first) = (b, false);
        }
    }
    row[heard.len()]
}

/// How well what was read fits every number up to `max` (index = number).
pub fn fit(words: &[&str], err: f64, max: usize, pad: bool) -> Arc<Vec<f64>> {
    type Key = (String, u32, usize, bool);
    static SEEN: LazyLock<Mutex<HashMap<Key, Arc<Vec<f64>>>>> = LazyLock::new(Default::default);
    let key = (words.join(" "), (err * 1000.0) as u32, max, pad);
    if let Some(v) = SEEN.lock().unwrap().get(&key) {
        return v.clone();
    }
    // Any of the words that noise makes may have to be left out.
    let stray: Vec<usize> = (0..words.len()).filter(|&i| matches!(words[i], "E" | "I" | "T" | "S" | "EE" | "H")).take(3).collect();
    let heard: Vec<(Vec<u8>, f64)> = (0..1usize << stray.len())
        .map(|m| {
            let left: Vec<&str> = (0..words.len()).filter(|i| !stray.iter().enumerate().any(|(k, s)| s == i && m >> k & 1 == 1)).map(|i| words[i]).collect();
            (elements(&left), (0.02 + 0.3 * err).powi(m.count_ones() as i32))
        })
        .filter(|h| !h.0.is_empty())
        .collect();
    let of = |n: u32| -> f64 {
        // With thousands of numbers those much longer or shorter than what
        // was heard (by more than a character) are not worth the time.
        let near = |x: &[u8], h: &[u8]| max <= LARGE || x.len().abs_diff(h.len()) <= 8;
        let fits = |v: &[(Vec<u8>, f64)]| v.iter().map(|(x, p)| p * heard.iter().filter(|(h, _)| near(x, h)).map(|(h, w)| w * pair(x, h, err)).sum::<f64>()).sum();
        if pad { fits(&SENT[n as usize]) } else { fits(&sent_forms(n, false)) }
    };
    let mut v = vec![0.0; max + 1];
    if max <= LARGE {
        v.iter_mut().enumerate().skip(1).for_each(|(n, x)| *x = of(n as u32));
    } else {
        let part = v.len().div_ceil(8);
        std::thread::scope(|s| {
            for (k, c) in v.chunks_mut(part).enumerate() {
                let of = &of;
                s.spawn(move || c.iter_mut().enumerate().filter(|(i, _)| k + i > 0).for_each(|(i, x)| *x = of((k * part + i) as u32)));
            }
        });
    }
    let v = Arc::new(v);
    let mut seen = SEEN.lock().unwrap();
    if seen.len() > 20_000 {
        seen.clear();
    }
    seen.insert(key, v.clone());
    v
}

/// What the next number of a station may be.
#[derive(Clone, Debug)]
pub struct Forecast {
    /// By rate, then by number.
    p: Vec<Vec<f64>>,
}

impl Forecast {
    /// Of a station not heard yet, this many minutes into the contest if
    /// that is known.
    pub fn new(minutes: Option<f64>) -> Forecast {
        // Even the fastest make fewer than four contacts per minute.
        let (max, top) = match minutes {
            Some(m) if m <= 90.0 => (400, 5.0 + 4.0 * m.max(0.0)),
            Some(m) if m <= 170.0 => (700, 5.0 + 4.0 * m),
            _ => (MAX, MAX as f64),
        };
        let one: Vec<f64> = (0..=max).map(|n| if n == 0 { 0.0 } else if n as f64 <= top { 1.0 } else { 0.01 }).collect();
        let mut f = Forecast { p: vec![one; RATES.len()] };
        f.scale();
        f
    }

    /// Whether the range is so wide that time matters.
    pub fn wide(&self) -> bool {
        self.p[0].len() > LARGE + 1
    }

    fn scale(&mut self) {
        let sum: f64 = self.p.iter().flatten().sum();
        if sum > 0.0 {
            self.p.iter_mut().flatten().for_each(|x| *x /= sum);
        }
    }

    /// `dt` seconds later, another contact.
    pub fn pass(&mut self, dt: f64) {
        // Soon after, it may be the same contact: the number sent again.
        let again = if dt < 10.0 { 0.6 } else { 0.03 };
        for (p, rate) in self.p.iter_mut().zip(RATES) {
            // Contacts between the two that were not read.
            let mean = rate * (dt - 15.0).max(1.0) / 60.0;
            let mut step = vec![0.0; 2];
            let mut q = (-mean).exp();
            let mut k = 0.0;
            while (k < mean || q > 1e-5) && step.len() < p.len() {
                step.push(0.0);
                let n = step.len();
                step[n - 3] += again * q;
                step[n - 2] += (1.0 - again) * q;
                k += 1.0;
                q *= mean / k;
            }
            let mut new = vec![0.0; p.len()];
            for (n, x) in p.iter().enumerate().filter(|x| *x.1 > 1e-12) {
                for (s, y) in new[n..].iter_mut().zip(&step) {
                    *s += x * y;
                }
            }
            *p = new;
        }
        self.scale();
    }

    /// The next reading is of the same contact, or with this chance of the
    /// one after it.
    pub fn maybe_next(&mut self, chance: f64) {
        for p in &mut self.p {
            for n in (1..p.len()).rev() {
                p[n] = (1.0 - chance) * p[n] + chance * p[n - 1];
            }
        }
    }

    /// These words were read as its number. `stray` is the chance that they
    /// are something else: another station's number.
    pub fn hear(&mut self, words: &[&str], err: f64, stray: f64) {
        let l = fit(words, err, self.p[0].len() - 1, true);
        let mean = l.iter().sum::<f64>() / l.len() as f64;
        if mean <= 0.0 {
            return;
        }
        for p in &mut self.p {
            p.iter_mut().zip(l.iter()).for_each(|(p, l)| *p *= (1.0 - stray) * l + stray * mean);
        }
        self.scale();
    }

    /// The most likely number and its probability.
    pub fn best(&self) -> (u32, f64) {
        (1..self.p[0].len()).map(|n| (n as u32, self.p.iter().map(|p| p[n]).sum())).fold((0, 0.0), |a: (u32, f64), b| if b.1 > a.1 { b } else { a })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Zones read on a recording, against the country file: is a number as
    /// certain as it is said to be? READINGS: lines "raw zone snr_db".
    #[test]
    #[ignore]
    fn certainty_on_a_recording() {
        let text = std::fs::read_to_string(std::env::var("READINGS").unwrap()).unwrap();
        let mut bins = [[0u32; 2]; 6];
        let mut said = [0.0; 6];
        let (mut plain, mut all, mut best) = (0, 0, 0);
        for l in text.lines() {
            let f: Vec<&str> = l.split_whitespace().collect();
            let (zone, snr): (u32, f32) = (f[1].parse().unwrap(), f[2].parse().unwrap());
            let l = fit(&[f[0]], error_rate(snr), 90, false);
            let sum: f64 = l.iter().sum();
            let (n, x) = (1..=90).map(|n| (n, l[n] / sum)).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            let b = [0.5, 0.7, 0.8, 0.9, 0.95].iter().filter(|e| x >= **e).count();
            bins[b][(n as u32 == zone) as usize] += 1;
            said[b] += x;
            all += 1;
            best += (n as u32 == zone) as u32;
            plain += (crate::rules::number(f[0]) == Some(zone)) as u32;
        }
        println!("as read {plain}/{all}, most likely {best}/{all}");
        for (b, s) in bins.iter().zip(said).filter(|b| b.0[0] + b.0[1] > 0) {
            let n = (b[0] + b[1]) as f64;
            println!("said {:.2}  right {:.2}  ({n})", s / n, b[1] as f64 / n);
        }
    }

    fn after(heard: &[(f64, &str)], now: f64) -> Forecast {
        let mut f = Forecast::new(Some(30.0));
        let mut last = None;
        for &(t, w) in heard {
            if let Some(l) = last {
                f.pass(t - l);
            }
            f.hear(&[w], 0.065, 0.05);
            last = Some(t);
        }
        f.pass(now - last.unwrap());
        f
    }

    #[test]
    fn length_in_dots() {
        assert_eq!(length("PARIS PARIS"), 93); // 50 and 43
    }

    #[test]
    fn next_number() {
        let f = after(&[(0.0, "T44"), (30.0, "T45"), (55.0, "T46")], 80.0);
        assert_eq!(f.best().0, 47);
        // A misread one among them does not matter.
        let f = after(&[(0.0, "T44"), (30.0, "T15"), (55.0, "T46")], 80.0);
        assert_eq!(f.best().0, 47);
    }

    #[test]
    fn reading_against_forecast() {
        let read = |w: &[&str]| {
            let mut f = after(&[(0.0, "T44"), (30.0, "T45"), (55.0, "T46")], 80.0);
            f.hear(w, 0.065, 0.01);
            f.best()
        };
        for w in [&["T47"][..], &["T4", "7"], &["47"], &["T47", "T47"], &["T4B"], &["TU7"], &["E", "T47"]] {
            let (n, p) = read(w);
            assert!(n == 47 && p > 0.9, "{w:?}: {n} {p}");
        }
        // A little further is believed when it was read well.
        let (n, p) = read(&["T49"]);
        assert!(n == 49 && p > 0.6, "{n} {p}");
        // Far off is not.
        assert!(read(&["147"]).1 < 0.95 || read(&["147"]).0 == 47);
    }

    #[test]
    fn nothing_known_about_the_station() {
        let read = |w: &[&str]| {
            let mut f = Forecast::new(Some(30.0));
            f.hear(w, 0.022, 0.01);
            f.best()
        };
        assert_eq!(forms(11, true).iter().map(|f| f.1).sum::<f64>().round(), 1.0);
        assert_eq!(read(&["T1A"]).0, 11);
        assert!(read(&["T47"]).0 == 47 && read(&["T47"]).1 > 0.9);
        let (n, p) = read(&["88", "88"]);
        assert!(n == 88 && p > 0.9, "{n} {p}");
        assert_eq!(read(&["8", "8"]).0, 8);
    }

    /// Large numbers, as on the second day of CQ WPX: read right, and soon
    /// enough for a live contact.
    #[test]
    fn large_numbers() {
        let mut f = Forecast::new(None);
        f.hear(&["3417"], 0.03, 0.06);
        f.pass(30.0);
        let t = std::time::Instant::now();
        f.hear(&["342T"], 0.03, 0.01);
        println!("hear {:?}", t.elapsed());
        for dt in [20.0, 60.0, 600.0] {
            let t = std::time::Instant::now();
            f.pass(dt);
            println!("pass {dt} {:?}", t.elapsed());
        }
        let mut f = Forecast::new(None);
        f.hear(&["5123"], 0.03, 0.01);
        assert_eq!(f.best().0, 5123);
        assert!(f.best().1 > 0.9, "{:?}", f.best());
    }
}
