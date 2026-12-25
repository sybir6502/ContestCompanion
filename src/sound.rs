//! Sound for practising: the station as it is on a recording of the band
//! (I/Q samples), our own keying and made-up answers, as an operator would
//! hear them. Played by aplay.

use crate::net::{Net, Status};
use crate::serial::keying;
use anyhow::{Context, Result, bail, ensure};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const RATE: f64 = 8000.0;
/// Pitch of the station and of our own signal [Hz].
const THEIRS: f64 = 600.0;
const OURS: f64 = 500.0;
/// Half the width of the receiver [Hz].
const HALF: f64 = 250.0;

pub enum Cmd {
    /// Listen to this frequency from this time on, through this skimmer;
    /// None: silence.
    Tune(Option<(f64, f64, usize)>),
    /// We send with our own radio for so many seconds: silence.
    Quiet(f64),
    /// From now on the station is made up, this strong [dB].
    MadeUp(f32),
    /// Somebody sends this, so many seconds from now.
    Send { text: String, wpm: f64, ours: bool, after: f64 },
    /// What was being sent has been stopped.
    Hush,
}

/// Where the band comes from.
pub enum Band {
    None,
    File(std::path::PathBuf),
    /// Skimmers with --audio-port.
    Net(Vec<String>),
}

/// The station to listen to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard<'a> {
    pub call: &'a str,
    pub freq_hz: f64,
    /// Which skimmer hears it.
    pub source: usize,
    /// In a contact with us (else only highlighted).
    pub worked: bool,
}

/// The loudspeaker, tuned only when that is needed.
pub struct Radio {
    tx: mpsc::Sender<Cmd>,
    tuned: Option<(String, f64, usize)>,
    pub status: Option<Status>,
}

impl Radio {
    pub fn new(tx: mpsc::Sender<Cmd>, status: Option<Status>) -> Radio {
        Radio { tx, tuned: None, status }
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    /// `again`: also if it is tuned there.
    pub fn listen(&mut self, to: Option<Heard>, again: bool, now: f64) {
        let same = match (&self.tuned, &to) {
            (Some(a), Some(b)) => a.0 == b.call && (a.1 - b.freq_hz).abs() < 100.0 && a.2 == b.source,
            (None, None) => true,
            _ => false,
        };
        if again || !same {
            self.tuned = to.map(|t| (t.call.to_string(), t.freq_hz, t.source));
            self.send(Cmd::Tune(to.map(|t| (t.freq_hz, now, t.source))));
        }
    }
}

/// A recording made with "skimmer decode --record".
struct Iq {
    file: BufReader<File>,
    rate: f64,
    center_hz: f64,
    start: f64,
}

impl Iq {
    fn open(path: &Path) -> Result<Iq> {
        let meta = format!("{}.meta", path.display());
        let text = std::fs::read_to_string(&meta).with_context(|| meta.clone())?;
        let get = |key: &str| {
            let v = text.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == key);
            v.and_then(|(_, v)| v.trim().parse::<f64>().ok()).with_context(|| format!("{meta}: no {key}"))
        };
        let q = Iq { rate: get("rate")?, center_hz: get("center_hz")?, start: get("start_unix")?, file: BufReader::with_capacity(1 << 16, File::open(path).with_context(|| path.display().to_string())?) };
        ensure!(q.rate >= RATE && q.rate % RATE == 0.0, "{meta}: the rate must be a multiple of {RATE}");
        Ok(q)
    }

    fn seek(&mut self, t: f64) {
        let n = ((t - self.start).max(0.0) * self.rate) as u64;
        // An error shows as silence.
        let _ = self.file.seek(SeekFrom::Start(4 * n));
    }
}

/// Something being sent: key down from, to (in samples of the output).
struct Cw {
    marks: Vec<(f64, f64)>,
    ours: bool,
}

pub struct Mixer {
    iq: Option<Iq>,
    net: Option<Net>,
    /// Samples from there, and the next one to use.
    fresh: ([[f64; 2]; 80], usize),
    quiet: u64,
    freq_hz: Option<f64>,
    made_up: Option<f32>,
    sending: Vec<Cw>,
    /// Output samples so far, and when the frequency was last changed.
    n: u64,
    tuned: u64,
    /// Oscillator that brings the station to zero, last two averages of the
    /// input, receiver filter.
    phase: f64,
    last: [f64; 2],
    taps: Vec<f64>,
    line: Vec<[f64; 2]>,
    level: f64,
    seed: u64,
}

impl Mixer {
    pub fn new(from: Band) -> Result<Mixer> {
        const N: usize = 201;
        let mid = (N / 2) as f64;
        let mut taps: Vec<f64> = (0..N)
            .map(|i| {
                let x = i as f64 - mid;
                let w = 2.0 * HALF / RATE;
                let sinc = if x == 0.0 { w } else { (std::f64::consts::PI * w * x).sin() / (std::f64::consts::PI * x) };
                sinc * (0.54 + 0.46 * (std::f64::consts::PI * x / mid).cos())
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        let (iq, net) = match from {
            Band::None => (None, None),
            Band::File(p) => (Some(Iq::open(&p)?), None),
            Band::Net(a) => (None, Some(Net::new(a))),
        };
        Ok(Mixer { iq, net, fresh: ([[0.0; 2]; 80], 80), quiet: 0, freq_hz: None, made_up: None, sending: Vec::new(), n: 0, tuned: 0, phase: 0.0, last: [0.0; 2], taps, line: vec![[0.0; 2]; N], level: 1e-9, seed: 1 })
    }

    pub fn take(&mut self, c: Cmd) {
        match c {
            Cmd::Tune(to) => {
                self.made_up = None;
                self.sending.clear();
                self.freq_hz = to.map(|t| t.0);
                self.level = 1e-9;
                self.quiet = 0;
                self.tuned = self.n;
                if let (Some(q), Some((_, t, _))) = (&mut self.iq, to) {
                    q.seek(t);
                }
                if let Some(n) = &mut self.net {
                    n.tune(to.map(|t| (t.2, t.0)));
                    self.fresh.1 = 80;
                }
            }
            Cmd::Hush => {
                self.sending.clear();
                self.quiet = 0;
            }
            Cmd::Quiet(s) => self.quiet = self.n + (s * RATE) as u64,
            Cmd::MadeUp(snr) => self.made_up = Some(snr),
            Cmd::Send { text, wpm, ours, after } => {
                let dot = 1.2 / wpm * RATE;
                let t0 = self.n as f64 + after * RATE;
                let marks = keying(&text).into_iter().map(|(a, b)| (t0 + a as f64 * dot, t0 + b as f64 * dot)).collect();
                self.sending.push(Cw { marks, ours });
            }
        }
    }

    fn noise(&mut self) -> f64 {
        // Sum of uniform numbers, near enough to a bell curve.
        (0..4)
            .map(|_| {
                self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (self.seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5
            })
            .sum()
    }

    /// One sample of the band around the station, at zero frequency.
    fn band(&mut self) -> [f64; 2] {
        if let Some(snr) = self.made_up {
            let a = 1.5 * 10f64.powf(-(snr.clamp(6.0, 50.0) as f64) / 20.0);
            return [a * self.noise(), a * self.noise()];
        }
        if let Some(n) = &mut self.net {
            if self.fresh.1 == self.fresh.0.len() {
                n.read(RATE, &mut self.fresh.0);
                self.fresh.1 = 0;
            }
            self.fresh.1 += 1;
            return self.fresh.0[self.fresh.1 - 1];
        }
        let (Some(q), Some(f)) = (&mut self.iq, self.freq_hz) else { return [0.0; 2] };
        let many = (q.rate / RATE) as usize;
        let step = -std::f64::consts::TAU * (f - q.center_hz) / q.rate;
        let mut buf = [0u8; 4 * 512];
        let raw = &mut buf[..4 * many.min(512)];
        if q.file.read_exact(raw).is_err() {
            return [0.0; 2];
        }
        // Average with falling and rising weights: nothing is folded into
        // the narrow part that is kept.
        let mut now = [0.0; 2];
        let mut next = [0.0; 2];
        for (k, s) in raw.chunks_exact(4).enumerate() {
            let (i, r) = (i16::from_le_bytes([s[0], s[1]]) as f64 / 32768.0, i16::from_le_bytes([s[2], s[3]]) as f64 / 32768.0);
            let (sin, cos) = self.phase.sin_cos();
            self.phase = (self.phase + step) % std::f64::consts::TAU;
            let v = [i * cos - r * sin, i * sin + r * cos];
            let w = k as f64 / many as f64;
            for c in 0..2 {
                now[c] += (1.0 - w) * v[c] / many as f64;
                next[c] += w * v[c] / many as f64;
            }
        }
        let out = [self.last[0] + now[0], self.last[1] + now[1]];
        self.last = next;
        out
    }

    /// Key down, with soft edges of 5 ms: 0 to 1.
    fn key(marks: &[(f64, f64)], n: f64) -> f64 {
        let edge = 0.005 * RATE;
        marks.iter().find(|m| n >= m.0 && n < m.1 + edge).map_or(0.0, |m| ((n - m.0) / edge).min((m.1 + edge - n) / edge).clamp(0.0, 1.0))
    }

    pub fn sample(&mut self) -> f64 {
        let n = self.n as f64;
        self.n += 1;
        self.sending.retain(|c| c.marks.last().is_some_and(|m| m.1 + 1000.0 > n));
        let x = if self.freq_hz.is_some() { self.band() } else { [0.0; 2] };
        self.line.rotate_right(1);
        self.line[0] = x;
        let b = self.line.iter().zip(&self.taps).fold([0.0; 2], |a, (x, t)| [a[0] + x[0] * t, a[1] + x[1] * t]);
        let tone = |f: f64| (std::f64::consts::TAU * f * n / RATE).sin_cos();
        let (sin, cos) = tone(THEIRS);
        let mut out = b[0] * cos - b[1] * sin;
        if self.made_up.is_none() {
            // The same loudness for all stations.
            let mag = (b[0] * b[0] + b[1] * b[1]).sqrt();
            self.level = if mag > self.level { self.level + 0.02 * (mag - self.level) } else { (self.level * 0.99997).max(1e-9) };
            out *= 0.3 / self.level;
        }
        // Fade in while the filter and the loudness settle: no click.
        out *= ((n - self.tuned as f64 - 300.0) / 400.0).clamp(0.0, 1.0);
        if self.n < self.quiet {
            out = 0.0;
        }
        let theirs: f64 = self.sending.iter().filter(|c| !c.ours).map(|c| Self::key(&c.marks, n)).sum();
        out += 0.3 * theirs * sin;
        // While we send, the receiver is silent.
        if self.sending.iter().any(|c| c.ours && c.marks.first().is_some_and(|a| a.0 <= n) && c.marks.last().is_some_and(|a| n < a.1 + 200.0)) {
            let ours: f64 = self.sending.iter().filter(|c| c.ours).map(|c| Self::key(&c.marks, n)).sum();
            out = 0.25 * ours * tone(OURS).0;
        }
        out.clamp(-0.9, 0.9)
    }
}

/// Plays in the background until the radio is dropped.
pub fn play(from: Band) -> Result<Radio> {
    let mut m = Mixer::new(from)?;
    let status = m.net.as_ref().map(Net::status);
    let mut child = Command::new("aplay")
        .args(["-q", "-t", "raw", "-f", "S16_LE", "-r", "8000", "-c", "1", "--buffer-time=200000", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("sound needs aplay (alsa-utils); --mute does without")?;
    let mut pipe = child.stdin.take().context("aplay")?;
    std::thread::sleep(Duration::from_millis(150));
    if let Some(s) = child.try_wait()? {
        bail!("aplay cannot play ({s}); --mute does without");
    }
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        const BLOCK: usize = 160; // 20 ms
        let start = Instant::now();
        let mut played = 0;
        loop {
            loop {
                match rx.try_recv() {
                    Ok(c) => m.take(c),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        drop(pipe);
                        let _ = child.wait();
                        return;
                    }
                }
            }
            let b: Vec<u8> = (0..BLOCK).flat_map(|_| ((m.sample() * 32767.0) as i16).to_le_bytes()).collect();
            if pipe.write_all(&b).is_err() {
                return;
            }
            // Not further ahead than aplay's buffer.
            played += BLOCK;
            let ahead = Duration::from_secs_f64(played as f64 / RATE).saturating_sub(start.elapsed());
            std::thread::sleep(ahead.saturating_sub(Duration::from_millis(250)));
        }
    });
    Ok(Radio::new(tx, status))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn power(v: &[f64], f: f64) -> f64 {
        let (a, b) = v.iter().enumerate().fold((0.0, 0.0), |a, (i, x)| {
            let (s, c) = (std::f64::consts::TAU * f * i as f64 / RATE).sin_cos();
            (a.0 + x * s, a.1 + x * c)
        });
        2.0 * (a * a + b * b).sqrt() / v.len() as f64
    }

    #[test]
    fn a_station_on_the_recording() {
        // Carriers at +5000 and +5600 Hz: tuned to the first, the second
        // is not heard, and the first is at 600 Hz.
        let p = std::env::temp_dir().join(format!("cc-sound-{}.cs16", std::process::id()));
        let raw: Vec<u8> = (0..128_000)
            .flat_map(|n| {
                let t = std::f64::consts::TAU * n as f64 / 64_000.0;
                let v = [(5000.0 * t).cos() + (5600.0 * t).cos(), (5000.0 * t).sin() + (5600.0 * t).sin()];
                v.map(|x| ((x * 3000.0) as i16).to_le_bytes()).concat()
            })
            .collect();
        std::fs::write(&p, raw).unwrap();
        let meta = format!("{}.meta", p.display());
        std::fs::write(&meta, "format = cs16\nrate = 64000\ncenter_hz = 7000000\nstart_unix = 100.5\n").unwrap();
        let mut m = Mixer::new(Band::File(p.clone())).unwrap();
        m.take(Cmd::Tune(Some((7_005_000.0, 100.5, 0))));
        let v: Vec<f64> = (0..12_000).map(|_| m.sample()).collect();
        std::fs::remove_file(&p).unwrap();
        std::fs::remove_file(&meta).unwrap();
        let v = &v[4000..];
        assert!(power(v, 600.0) > 0.2, "{}", power(v, 600.0));
        assert!(power(v, 1200.0) < 0.005, "{}", power(v, 1200.0));
        assert!(power(v, 0.0) < 0.005);
    }

    #[test]
    fn both_sides_are_heard() {
        let mut m = Mixer::new(Band::None).unwrap();
        m.take(Cmd::Tune(Some((7_005_000.0, 0.0, 0))));
        m.take(Cmd::MadeUp(30.0));
        m.take(Cmd::Send { text: "T".into(), wpm: 6.0, ours: true, after: 0.0 }); // 0.6 s
        m.take(Cmd::Send { text: "T".into(), wpm: 6.0, ours: false, after: 1.0 });
        let v: Vec<f64> = (0..16_000).map(|_| m.sample()).collect();
        assert!(power(&v[400..4400], 500.0) > 0.2 && power(&v[400..4400], 600.0) < 0.01);
        assert!(power(&v[8400..12_400], 600.0) > 0.25);
        m.take(Cmd::Send { text: "T".into(), wpm: 6.0, ours: true, after: 0.0 });
        m.take(Cmd::Hush);
        let hushed: Vec<f64> = (0..2000).map(|_| m.sample()).collect();
        assert!(power(&hushed, 500.0) < 0.05);
        let quiet = power(&v[14_000..16_000], 600.0);
        assert!(quiet > 0.0 && quiet < 0.05, "{quiet}");
    }
}
