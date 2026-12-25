//! Icom IC-7300 over CI-V, from the control command table of its manual. Not
//! tried on a radio yet.
//!
//! It takes the text of a transmission in one command and keys it by itself, so
//! nothing in its memories changes. With BK-IN off it does not transmit. While
//! it sends its SWR meter is watched.

use super::{ANSWER, NEAR, Plan, Port, Radio, Said, check};
use anyhow::{Result, bail, ensure};
use std::io::ErrorKind;
use std::time::Instant;

const RADIO: u8 = 0x94;
const US: u8 = 0xE0;
const OK: u8 = 0xFB;
const REFUSED: u8 = 0xFA;
/// The longest text it takes.
const LONGEST: usize = 30;
/// SWR meter: reading, SWR.
const SWR: [(f64, f64); 4] = [(0.0, 1.0), (48.0, 1.5), (80.0, 2.0), (120.0, 3.0)];
/// Twice in a row above this ends the transmission.
const MAX_SWR: u64 = 120;
/// It has finished when it was found receiving so many times in a row, 0.2 s
/// apart: between words it may receive as well.
const DONE: u32 = 6;

fn swr(level: u64) -> f64 {
    let x = level as f64;
    let w = SWR.windows(2).find(|w| x <= w[1].0).unwrap_or(&SWR[2..]);
    w[0].1 + (x - w[0].0) / (w[1].0 - w[0].0) * (w[1].1 - w[0].1)
}

/// Two digits in a byte, the highest first.
fn number(b: &[u8]) -> Option<u64> {
    b.iter().try_fold(0, |v, x| (x >> 4 < 10 && x & 15 < 10).then(|| v * 100 + (x >> 4) as u64 * 10 + (x & 15) as u64))
}

fn digits<const N: usize>(mut v: u64) -> [u8; N] {
    let mut b = [0; N];
    for x in b.iter_mut().rev() {
        *x = (v / 10 % 10 << 4 | v % 10) as u8;
        v /= 100;
    }
    b
}

pub struct Icom {
    port: Box<dyn Port>,
    /// A transmission of ours is on.
    on: bool,
    /// For the look at it every 0.1 s.
    turn: bool,
    high: u32,
    idle: u32,
    worst: u64,
}

impl Icom {
    pub fn new(port: Box<dyn Port>) -> Icom {
        Icom { port, on: false, turn: false, high: 0, idle: 0, worst: 0 }
    }

    /// The answer to a command: its data after the command, or `OK` or
    /// `REFUSED` alone. None: no answer. An error: the port has gone.
    fn ask(&mut self, cmd: &[u8]) -> Result<Option<Vec<u8>>> {
        self.port.write_all(&[&[0xFE, 0xFE, RADIO, US], cmd, &[0xFD]].concat())?;
        self.port.flush()?;
        let (end, mut got) = (Instant::now() + ANSWER, Vec::new());
        while Instant::now() < end {
            let mut b = [0u8; 1];
            match self.port.read(&mut b) {
                Ok(1) if b[0] == 0xFD => {
                    // Its echo of our command, or news for everybody, are
                    // addressed otherwise.
                    let f = got.iter().position(|x| *x != 0xFE).map_or(&[][..], |i| &got[i..]);
                    if let [US, RADIO, data @ ..] = f {
                        if matches!(data, [OK] | [REFUSED]) {
                            return Ok(Some(data.to_vec()));
                        }
                        // What may be left of a longer command than was asked.
                        if let Some(d) = data.strip_prefix(cmd) {
                            return Ok(Some(d.to_vec()));
                        }
                    }
                    got.clear();
                }
                Ok(1) => got.push(b[0]),
                Ok(_) => bail!("the port is closed"),
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(None)
    }

    fn get(&mut self, cmd: &[u8], what: &str) -> Result<Vec<u8>> {
        match self.ask(cmd)? {
            Some(d) if d == [REFUSED] || d == [OK] || d.is_empty() => bail!("the radio does not tell its {what}"),
            Some(d) => Ok(d),
            None => bail!("the radio does not answer ({what})"),
        }
    }

    fn set(&mut self, cmd: &[u8], what: &str) -> Result<()> {
        match self.ask(cmd)? {
            Some(d) if d == [OK] => Ok(()),
            Some(_) => bail!("the radio refuses the {what}"),
            None => bail!("the radio does not answer ({what})"),
        }
    }

    fn freq(&mut self) -> Result<f64> {
        let mut d = self.get(&[0x03], "frequency")?;
        d.reverse(); // here the lowest digits come first
        match number(&d) {
            Some(f) if d.len() == 5 => Ok(f as f64),
            _ => bail!("the radio's frequency cannot be read"),
        }
    }

    fn cw(&mut self) -> Result<bool> {
        Ok(matches!(self.get(&[0x04], "mode")?[0], 0x03 | 0x07))
    }

    fn is_off(&mut self, cmd: &[u8], what: &str) -> Result<bool> {
        Ok(self.get(cmd, what)? == [0])
    }
}

impl Radio for Icom {
    fn begin(&mut self, plan: &Plan) -> Result<String> {
        self.get(&[0x19, 0x00], "kind: is it an IC-7300 with CI-V address 94h?")?;
        if !plan.transmit {
            return Ok("Radio connected, it is tuned only".into());
        }
        ensure!((6..=48).contains(&plan.wpm), "the IC-7300 sends at 6 to 48 WPM: --wpm");
        let power = self.get(&[0x14, 0x0A], "power")?;
        let power = number(&power).map_or("?".into(), |p| format!("{:.0}", p as f64 / 2.55));
        let off = self.is_off(&[0x16, 0x47], "break-in")?;
        Ok(format!("Radio connected, power {power}%, {}", if off { "BK-IN off: nothing goes out" } else { "BK-IN on: Enter TRANSMITS" }))
    }

    fn tune(&mut self, hz: f64) -> Result<()> {
        let mut d: [u8; 5] = digits(hz.round() as u64);
        d.reverse();
        // Out of a memory channel, whichever VFO it is.
        self.set(&[0x07], "VFO")?;
        self.set(&[&[0x05], &d[..]].concat(), "frequency")?;
        let f = self.freq()?;
        ensure!((f - hz).abs() <= 10.0, "the radio stays on {:.2} kHz", f / 1e3);
        if !self.cw()? {
            self.set(&[0x06, 0x03], "mode")?;
            ensure!(self.cw()?, "the radio does not go to CW");
        }
        // Transmit where we listen: no split, no offset.
        self.set(&[0x0F, 0x00], "end of split")?;
        self.set(&[0x21, 0x02, 0x00], "end of \u{2202}TX")
    }

    fn send(&mut self, plan: &Plan, text: &str, hz: f64) -> Result<bool> {
        ensure!(text.len() <= LONGEST, "the radio takes {LONGEST} characters at most");
        let f = self.freq()?;
        ensure!((f - hz).abs() <= NEAR, "the radio is on {:.2} kHz, not with the station: t tunes it", f / 1e3);
        check(plan, text, f)?;
        ensure!(self.cw()?, "the radio is not in CW: t sets it");
        ensure!(self.is_off(&[0x0F], "split")?, "the radio is in split: t ends it");
        ensure!(self.is_off(&[0x21, 0x02], "\u{2202}TX")?, "the radio has \u{2202}TX on: t ends it");
        // 6 to 48 WPM are 0 to 255.
        let speed = ((plan.wpm.clamp(6, 48) - 6) as f64 * 255.0 / 42.0).round() as u64;
        self.set(&[&[0x14, 0x0C], &digits::<2>(speed)[..]].concat(), "speed")?;
        let is = number(&self.get(&[0x14, 0x0C], "speed")?);
        ensure!(is.is_some_and(|s| s.abs_diff(speed) <= 6), "the radio does not take the speed of {} WPM", plan.wpm);
        // Its TRANSMIT button does what BK-IN does.
        let on = !self.is_off(&[0x16, 0x47], "break-in")? || !self.is_off(&[0x1C, 0x00], "state")?;
        if let Err(e) = self.set(&[&[0x17], text.as_bytes()].concat(), "text") {
            // It may have begun all the same.
            self.stop()?;
            return Err(e);
        }
        (self.on, self.high, self.idle, self.worst) = (on, 0, 0, 0);
        Ok(on)
    }

    fn stop(&mut self) -> Result<()> {
        self.on = false;
        self.ask(&[0x17, 0xFF])?;
        self.ask(&[0x1C, 0x00, 0x00]).map(drop)
    }

    fn transmitting(&mut self) -> Result<bool> {
        Ok(!self.is_off(&[0x1C, 0x00], "state")?)
    }

    fn alive(&mut self) -> Result<()> {
        self.freq().map(drop)
    }

    fn news(&mut self) -> Result<Option<Said>> {
        if !self.on {
            return Ok(None);
        }
        self.turn = !self.turn;
        if self.turn {
            let level = self.ask(&[0x15, 0x12])?.and_then(|d| number(&d)).unwrap_or(0);
            self.worst = self.worst.max(level);
            self.high = if level > MAX_SWR { self.high + 1 } else { 0 };
            if self.high >= 2 {
                self.stop()?;
                return Ok(Some(Said::Failed(format!("SWR {}{:.1}: stopped", if level > 120 { "over " } else { "" }, swr(level.min(120))))));
            }
            return Ok(None);
        }
        self.idle = if self.ask(&[0x1C, 0x00])? == Some(vec![0]) { self.idle + 1 } else { 0 };
        if self.idle < DONE {
            return Ok(None);
        }
        self.on = false;
        Ok(Some(Said::Note(if self.worst == 0 { "Sent".into() } else { format!("Sent, SWR {:.1}", swr(self.worst)) })))
    }

    fn silent(&self) -> &'static str {
        "BK-IN is off, nothing goes out"
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Do, Rig};
    use super::*;
    use std::collections::VecDeque;
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    /// An IC-7300, as its manual tells. It echoes every command.
    struct Fake {
        freq: [u8; 5],
        mode: u8,
        split: u8,
        dtx: u8,
        bk: u8,
        speed: [u8; 2],
        swr: [u8; 2],
        tx: bool,
        refuse: u8,
        log: Vec<String>,
        out: VecDeque<u8>,
        part: Vec<u8>,
    }

    type Shared = Arc<Mutex<Fake>>;

    fn fake(khz: u64) -> Shared {
        let mut freq: [u8; 5] = digits(khz * 1000);
        freq.reverse();
        Arc::new(Mutex::new(Fake { freq, mode: 3, split: 0, dtx: 0, bk: 1, speed: [0; 2], swr: [0, 0x48], tx: false, refuse: 0, log: vec![], out: VecDeque::new(), part: vec![] }))
    }

    impl Fake {
        fn run(&mut self, f: &[u8]) {
            self.out.extend(f); // echo
            // And news for everybody, as after turning the knob.
            self.out.extend([0xFE, 0xFE, 0x00, 0x94, 0x00, 1, 2, 3, 4, 5, 0xFD]);
            let c = &f[4..f.len() - 1];
            assert_eq!(f[..4], [0xFE, 0xFE, 0x94, 0xE0]);
            let data: Vec<u8> = match c {
                [0x19, 0] => vec![0x94],
                [0x03] => self.freq.to_vec(),
                [0x04] => vec![self.mode, 1],
                [0x0F] => vec![self.split],
                [0x21, 2] => vec![self.dtx],
                [0x16, 0x47] => vec![self.bk],
                [0x14, 0x0A] => vec![0x01, 0x28],
                [0x14, 0x0C] => self.speed.to_vec(),
                [0x15, 0x12] => self.swr.to_vec(),
                [0x1C, 0] => vec![self.tx as u8],
                _ => {
                    self.log.push(if c[0] == 0x17 && c[1] != 0xFF { format!("17 {}", String::from_utf8_lossy(&c[1..])) } else { c.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ") });
                    let ok = c[0] != self.refuse;
                    match c {
                        _ if !ok => {}
                        [0x05, f @ ..] => self.freq.copy_from_slice(f),
                        [0x06, m] => self.mode = *m,
                        [0x0F, x] => self.split = *x,
                        [0x21, 2, x] => self.dtx = *x,
                        [0x14, 0x0C, s @ ..] => self.speed.copy_from_slice(s),
                        [0x17, 0xFF] | [0x1C, 0, 0] => self.tx = false,
                        [0x17, ..] => self.tx = self.bk > 0,
                        _ => {}
                    }
                    self.out.extend([0xFE, 0xFE, 0xE0, 0x94, if ok { 0xFB } else { 0xFA }, 0xFD]);
                    return;
                }
            };
            self.out.extend([&[0xFE, 0xFE, 0xE0, 0x94], c, &data, &[0xFD]].concat());
        }
    }

    struct Wire(Shared);

    impl Read for Wire {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            b[0] = self.0.lock().unwrap().out.pop_front().ok_or(ErrorKind::TimedOut)?;
            Ok(1)
        }
    }

    impl Write for Wire {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let mut f = self.0.lock().unwrap();
            for x in b {
                f.part.push(*x);
                if *x == 0xFD {
                    let p = std::mem::take(&mut f.part);
                    f.run(&p);
                }
            }
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn start(f: &Shared) -> (Rig, mpsc::Receiver<Said>) {
        let (tx, rx) = mpsc::channel();
        let f = f.clone();
        let plan = Plan { offset: 0.0, transmit: true, wpm: 27, allows: Box::new(|hz| hz < 14_350e3) };
        (Rig::new(move || Ok(Box::new(Icom::new(Box::new(Wire(f.clone())))) as Box<dyn Radio>), plan, move |s| drop(tx.send(s))), rx)
    }

    fn said(rx: &mpsc::Receiver<Said>) -> String {
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Said::Note(s) => format!("N {s}"),
            Said::Failed(s) => format!("F {s}"),
            Said::Link(up, s) => format!("{} {s}", if up { "+" } else { "-" }),
        }
    }

    fn call() -> Do {
        Do::Send { text: "SQ5TK 5NN TT1".into(), freq_hz: 14_025e3, secs: 5.0 }
    }

    fn log(f: &Shared) -> Vec<String> {
        std::mem::take(&mut f.lock().unwrap().log)
    }

    #[test]
    fn tunes_and_sends() {
        let f = fake(7_010);
        {
            let mut f = f.lock().unwrap();
            (f.mode, f.split, f.dtx) = (1, 1, 1);
        }
        let (r, rx) = start(&f);
        assert_eq!(said(&rx), "+ Radio connected, power 50%, BK-IN on: Enter TRANSMITS");
        r.send(Do::Tune(14_025_120.0));
        assert_eq!(said(&rx), "N Radio on 14025.12 kHz");
        assert_eq!(log(&f), ["07", "05 20 51 02 14 00", "06 03", "0F 00", "21 02 00"]);
        r.send(call());
        assert_eq!(said(&rx), "N Sending: SQ5TK 5NN TT1   (Esc stops)");
        assert_eq!(log(&f), ["14 0C 01 28", "17 SQ5TK 5NN TT1"]);
        std::thread::sleep(Duration::from_millis(350));
        f.lock().unwrap().tx = false;
        assert_eq!(said(&rx), "N Sent, SWR 1.5");
        r.send(call());
        said(&rx);
        r.send(Do::Stop);
        r.send(call());
        said(&rx);
        drop(r); // the end of the program is the end of it
        let l = log(&f);
        assert_eq!(l.iter().filter(|x| *x == "17 FF").count(), 2);
        assert_eq!(l[l.len() - 2..], ["17 FF", "1C 00 00"]);
        assert!(!f.lock().unwrap().tx);
    }

    #[test]
    fn stops_at_a_high_swr() {
        let f = fake(14_025);
        f.lock().unwrap().swr = [0x01, 0x90];
        let (r, rx) = start(&f);
        said(&rx);
        r.send(call());
        said(&rx);
        assert_eq!(said(&rx), "F SWR over 3.0: stopped");
        assert!(!f.lock().unwrap().tx);
        drop(r);
    }

    #[test]
    fn does_not_send() {
        let try_it = |change: fn(&mut Fake), why: &str| {
            let f = fake(14_025);
            change(&mut f.lock().unwrap());
            let (r, rx) = start(&f);
            said(&rx);
            r.send(call());
            let s = said(&rx);
            assert!(s.starts_with("F Not sent") && s.contains(why), "{s}");
            assert!(!f.lock().unwrap().tx);
            drop(r);
        };
        try_it(|f| f.freq[1] = 0x70, "t tunes it");
        try_it(|f| f.mode = 1, "not in CW");
        try_it(|f| f.split = 1, "split");
        try_it(|f| f.dtx = 1, "\u{2202}TX");
        try_it(|f| f.refuse = 0x14, "refuses the speed");
        try_it(|f| f.refuse = 0x17, "refuses the text");
        let f = fake(14_025);
        f.lock().unwrap().bk = 0;
        let (r, rx) = start(&f);
        assert!(said(&rx).ends_with("BK-IN off: nothing goes out"));
        r.send(call());
        assert!(said(&rx).starts_with("N BK-IN is off"));
        drop(r);
        // It is for the operator to switch on, and so is the power.
        assert!(!log(&f).iter().any(|c| c.starts_with("16") || c.starts_with("14 0A")));
    }

    #[test]
    fn numbers() {
        assert_eq!(digits::<5>(14_025_120), [0x00, 0x14, 0x02, 0x51, 0x20]);
        assert_eq!((number(&[0x01, 0x28]), number(&[0x0A])), (Some(128), None));
        assert!((swr(64) - 1.75).abs() < 1e-9 && (swr(120) - 3.0).abs() < 1e-9);
    }
}
