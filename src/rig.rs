//! The operator's radio, a Yaesu FTX-1 on its USB port: put on the frequency
//! of the station to work, and, if the operator wants that, made to send the
//! text of a key press.
//!
//! The text goes into CW memory 5 of the radio and is played from there. So
//! the radio does the keying, a transmission ends by itself whatever happens to
//! this program, and with BK-IN off all is heard in the sidetone and nothing
//! goes out. The program never switches BK-IN on and never changes the power.
//!
//! The commands are those of Hamlib's driver and have not been tried on a
//! radio yet; what is written is read back before anything is sent.

use anyhow::{Context, Result, bail, ensure};
use std::io::{ErrorKind, Read, Write};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long the radio may take to answer.
const ANSWER: Duration = Duration::from_millis(400);
/// A transmission is stopped if it goes on this much longer than it should [s].
/// Semi break-in may hold the transmitter for up to 3 s.
const TOO_LONG: f64 = 4.0;
/// No text we send takes longer than this [s].
const LONGEST: f64 = 25.0;
/// Turned away from the station by hand further than this, it is elsewhere [Hz].
const NEAR: f64 = 500.0;
/// Beacons of the NCDXF, and how far to stay away [Hz].
const BEACONS: [f64; 5] = [14_100e3, 18_110e3, 21_150e3, 24_930e3, 28_200e3];
const BEACON_ROOM: f64 = 500.0;

pub enum Do {
    /// To this frequency, in CW.
    Tune(f64),
    /// Send this to the station on this frequency; it takes so many seconds.
    Send { text: String, freq_hz: f64, secs: f64 },
    /// End the transmission now.
    Stop,
}

pub enum Said {
    Note(String),
    /// Nothing was sent, or not all of it.
    Failed(String),
    /// Connected, or not.
    Link(bool, String),
}

pub trait Port: Read + Write + Send {}
impl<T: Read + Write + Send> Port for T {}

/// How to use the radio.
pub struct Plan {
    /// Added to the frequencies of the skimmer [Hz].
    pub offset: f64,
    /// Send, not only tune.
    pub transmit: bool,
    pub wpm: u32,
    /// Where contacts count.
    pub allows: Box<dyn Fn(f64) -> bool + Send>,
}

/// The radio's port, without raising DTR or RTS: they may key the transmitter.
pub fn open(path: &str, baud: u32) -> Result<Box<dyn Port>> {
    let p = serialport::new(path, baud).timeout(Duration::from_millis(50)).dtr_on_open(false).open();
    let mut p = p.with_context(|| path.to_string())?;
    // Not every port has these lines.
    let _ = p.write_request_to_send(false);
    let _ = p.write_data_terminal_ready(false);
    Ok(Box::new(p))
}

struct Cat {
    port: Box<dyn Port>,
}

impl Cat {
    fn put(&mut self, cmd: &str) -> Result<()> {
        self.port.write_all(cmd.as_bytes())?;
        Ok(self.port.flush()?)
    }

    /// What the radio answers to `cmd`, from `head` on, without the `;`.
    /// Anything else that comes before is left out: a `?` may be about an
    /// earlier command.
    fn ask(&mut self, cmd: &str, head: &str) -> Result<String> {
        self.put(cmd)?;
        let (end, mut got, mut refused) = (Instant::now() + ANSWER, Vec::new(), false);
        while Instant::now() < end {
            let mut b = [0u8; 1];
            match self.port.read(&mut b) {
                Ok(1) if b[0] == b';' => {
                    let s = String::from_utf8_lossy(&got).trim().to_string();
                    if s.starts_with(head) {
                        return Ok(s);
                    }
                    refused |= s == "?";
                    got.clear();
                }
                Ok(1) => got.push(b[0]),
                Ok(_) => bail!("the port is closed"),
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(e) => return Err(e.into()),
            }
        }
        if refused { bail!("the radio refuses {cmd}") } else { bail!("the radio does not answer {cmd}") }
    }

    fn freq(&mut self) -> Result<f64> {
        let s = self.ask("FA;", "FA")?;
        s[2..].parse().with_context(|| format!("{s}: not a frequency"))
    }

    fn cw(&mut self) -> Result<bool> {
        Ok(matches!(self.ask("MD0;", "MD0")?.as_str(), "MD03" | "MD07"))
    }

    fn break_in(&mut self) -> Result<bool> {
        Ok(self.ask("BI;", "BI")? != "BI0")
    }

    fn tune(&mut self, hz: f64) -> Result<()> {
        let set = format!("FA{:09.0};", hz);
        self.put(&set)?;
        if (self.freq()? - hz).abs() > 10.0 {
            // From a memory channel back to the VFO.
            self.put("VM000;")?;
            self.put(&set)?;
            let f = self.freq()?;
            ensure!((f - hz).abs() <= 10.0, "the radio stays on {:.2} kHz", f / 1e3);
        }
        if !self.cw()? {
            self.put("MD03;")?;
            ensure!(self.cw()?, "the radio does not go to CW");
        }
        // Transmit where we listen, not on the other receiver.
        self.put("FT0;")
    }

    /// Text memory 5, and what is in it now.
    fn memory(&mut self, text: &str) -> Result<()> {
        // The radio's own mark for the end of the text.
        self.put(&format!("KM5{text}}};"))?;
        let s = self.ask("KM5;", "KM")?;
        let is = s[2..].trim().trim_end_matches('}').trim_end();
        // With or without the number of the memory in front.
        ensure!(is == text || is.strip_prefix('5') == Some(text), "CW memory 5 has {is:?} instead of {text:?}");
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        // Both, whatever comes of the first.
        let a = self.put("KY00;");
        self.put("TX0;").and(a)
    }

    /// Get to know the radio.
    fn begin(&mut self, plan: &Plan) -> Result<String> {
        self.put("AI0;")?;
        let id = self.ask("ID;", "ID")?;
        ensure!(id == "ID0840", "not an FTX-1 ({id})");
        if !plan.transmit {
            return Ok("Radio connected, it is tuned only".into());
        }
        let power = self.ask("PC;", "PC")?;
        let watts = power.get(3..).and_then(|w| w.parse::<f64>().ok()).map_or("? W".into(), |w| format!("{w} W"));
        Ok(format!("Radio connected, {watts}, {}", if self.break_in()? { "BK-IN on: Enter TRANSMITS" } else { "BK-IN off: sidetone only" }))
    }

    fn send(&mut self, plan: &Plan, text: &str, hz: f64) -> Result<bool> {
        ensure!(plan.transmit, "transmitting is not switched on (--transmit)");
        ensure!(!text.is_empty() && text.len() <= 49 && text.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || " /?".contains(c)), "{text:?} cannot be sent");
        let f = self.freq()?;
        ensure!((f - hz).abs() <= NEAR, "the radio is on {:.2} kHz, not with the station: t tunes it", f / 1e3);
        ensure!((plan.allows)(f), "{:.2} kHz is outside the contest", f / 1e3);
        ensure!(BEACONS.iter().all(|b| (b - f).abs() > BEACON_ROOM), "{:.2} kHz belongs to the beacons", f / 1e3);
        ensure!(self.cw()?, "the radio is not in CW: t sets it");
        ensure!(self.ask("FT;", "FT")? == "FT0", "the radio transmits on its other receiver: t sets it");
        // Its speed is what the length of the transmission is counted from.
        self.put(&format!("KS{:03};", plan.wpm))?;
        ensure!(self.ask("KS;", "KS")? == format!("KS{:03}", plan.wpm), "the radio does not take the speed of {} WPM", plan.wpm);
        self.memory(text)?;
        let on = self.break_in()?;
        self.put("KY05;")?;
        Ok(on)
    }
}

pub struct Rig {
    tx: Option<mpsc::Sender<Do>>,
    thread: Option<JoinHandle<()>>,
}

impl Rig {
    pub fn new(open: impl Fn() -> Result<Box<dyn Port>> + Send + 'static, plan: Plan, say: impl Fn(Said) + Send + 'static) -> Rig {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::spawn(move || work(open, plan, say, rx));
        Rig { tx: Some(tx), thread: Some(thread) }
    }

    pub fn send(&self, d: Do) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(d);
        }
    }
}

/// The program ends: so does what it sends.
impl Drop for Rig {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn work(open: impl Fn() -> Result<Box<dyn Port>>, plan: Plan, say: impl Fn(Said), rx: mpsc::Receiver<Do>) {
    let mut told = String::new();
    loop {
        let e = match open().and_then(|port| {
            let mut c = Cat { port };
            let hello = c.begin(&plan)?;
            Ok((c, hello))
        }) {
            Ok((mut c, hello)) => {
                say(Said::Link(true, hello));
                told.clear();
                match serve(&mut c, &plan, &say, &rx) {
                    Ok(()) => return,
                    Err(e) => e,
                }
            }
            Err(e) => e,
        };
        let e = format!("Radio: {e:#}");
        // Once, not every 2 s over the other notes.
        if e != told {
            say(Said::Link(false, e.clone()));
            told = e;
        }
        let again = Instant::now() + Duration::from_secs(2);
        loop {
            match rx.recv_timeout(again.saturating_duration_since(Instant::now())) {
                // Never later, when the connection is back.
                Ok(Do::Send { .. }) => say(Said::Failed("Not sent: no connection to the radio".into())),
                Ok(Do::Tune(_)) => say(Said::Note("Not tuned: no connection to the radio".into())),
                Ok(Do::Stop) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// Until the program ends; an error means that the connection is lost.
fn serve(c: &mut Cat, plan: &Plan, say: &impl Fn(Said), rx: &mpsc::Receiver<Do>) -> Result<()> {
    // When what we send should be over at the latest.
    let mut over: Option<Instant> = None;
    loop {
        // Now and then see whether the radio is still there.
        let wait = over.map_or(Duration::from_secs(5), |t| t.saturating_duration_since(Instant::now()));
        match rx.recv_timeout(wait) {
            Ok(Do::Tune(hz)) => {
                if over.is_some() {
                    c.stop()?;
                    over = None;
                }
                let hz = hz + plan.offset;
                match c.tune(hz) {
                    Ok(()) => say(Said::Note(format!("Radio on {:.2} kHz", hz / 1e3))),
                    Err(e) => say(Said::Note(format!("Not tuned: {e:#}"))),
                }
            }
            Ok(Do::Send { text, freq_hz, secs }) => match c.send(plan, &text, freq_hz + plan.offset) {
                Ok(on) => {
                    over = Some(Instant::now() + Duration::from_secs_f64((secs + TOO_LONG).min(LONGEST)));
                    say(Said::Note(format!("{}: {text}   (Esc stops)", if on { "Sending" } else { "Sidetone only, BK-IN is off" })));
                }
                Err(e) => say(Said::Failed(format!("Not sent: {e:#}"))),
            },
            Ok(Do::Stop) => {
                c.stop()?;
                over = None;
            }
            Err(mpsc::RecvTimeoutError::Timeout) if over.is_some() => {
                over = None;
                // No answer: rather once too often.
                if c.ask("TX;", "TX").map_or(true, |s| s != "TX0") {
                    c.stop()?;
                    say(Said::Note("The radio was still transmitting: stopped".into()));
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => drop(c.ask("ID;", "ID")?),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if over.is_some() {
                    c.stop()?;
                }
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    /// An FTX-1, as far as Hamlib's driver tells.
    #[derive(Default)]
    struct Fake {
        freq: String,
        mode: String,
        ft: String,
        bi: String,
        ks: String,
        mem: String,
        /// Does not take texts.
        stubborn: bool,
        /// Always transmits.
        stuck: bool,
        gone: bool,
        log: Vec<String>,
        out: VecDeque<u8>,
        part: String,
    }

    impl Fake {
        fn on(freq: &str) -> Arc<Mutex<Fake>> {
            Arc::new(Mutex::new(Fake { freq: freq.into(), mode: "2".into(), ft: "1".into(), bi: "1".into(), ks: "020".into(), mem: "R 5NN K}".into(), ..Fake::default() }))
        }
        fn run(&mut self, c: &str) {
            let (head, arg) = c.split_at(2);
            let set = |x: &mut String| *x = arg.into();
            let answer = match (head, arg) {
                ("ID", "") => "ID0840".into(),
                ("PC", "") => "PC15.5".into(),
                ("FA", "") => format!("FA{}", self.freq),
                ("MD", "0") => format!("MD0{}", self.mode),
                ("FT", "") => format!("FT{}", self.ft),
                ("BI", "") => format!("BI{}", self.bi),
                ("KS", "") => format!("KS{}", self.ks),
                ("KM", "5") => format!("KM{}", self.mem),
                ("TX", "") => format!("TX{}", self.stuck as u8),
                _ => {
                    self.log.push(c.into());
                    match head {
                        "FA" => set(&mut self.freq),
                        "FT" => set(&mut self.ft),
                        "KS" => set(&mut self.ks),
                        "MD" => self.mode = arg[1..].into(),
                        "KM" if !self.stubborn => self.mem = arg[1..].into(),
                        _ => {}
                    }
                    return;
                }
            };
            self.out.extend(format!("{answer};").bytes());
        }
    }

    struct Wire(Arc<Mutex<Fake>>);

    impl Read for Wire {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let mut f = self.0.lock().unwrap();
            if f.gone {
                return Err(ErrorKind::BrokenPipe.into());
            }
            match f.out.pop_front() {
                Some(x) => {
                    b[0] = x;
                    Ok(1)
                }
                None => Err(ErrorKind::TimedOut.into()),
            }
        }
    }

    impl Write for Wire {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let mut f = self.0.lock().unwrap();
            if f.gone {
                return Err(ErrorKind::BrokenPipe.into());
            }
            for c in b {
                if *c == b';' {
                    let s = std::mem::take(&mut f.part);
                    f.run(&s);
                } else {
                    f.part.push(*c as char);
                }
            }
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn plan(transmit: bool) -> Plan {
        Plan { offset: 20.0, transmit, wpm: 28, allows: Box::new(|hz| (14_000e3..=14_350e3).contains(&hz)) }
    }

    fn start(f: &Arc<Mutex<Fake>>, transmit: bool) -> (Rig, mpsc::Receiver<Said>) {
        let (tx, rx) = mpsc::channel();
        let f = f.clone();
        let open = move || {
            ensure!(!f.lock().unwrap().gone, "no port");
            Ok(Box::new(Wire(f.clone())) as Box<dyn Port>)
        };
        (Rig::new(open, plan(transmit), move |s| drop(tx.send(s))), rx)
    }

    /// What it says next, with a letter for the kind.
    fn said(rx: &mpsc::Receiver<Said>) -> String {
        match rx.recv_timeout(Duration::from_secs(8)).unwrap() {
            Said::Note(s) => format!("N {s}"),
            Said::Failed(s) => format!("F {s}"),
            Said::Link(up, s) => format!("{} {s}", if up { "+" } else { "-" }),
        }
    }

    fn call(freq_hz: f64) -> Do {
        Do::Send { text: "SQ5TK".into(), freq_hz, secs: 3.0 }
    }

    fn log(f: &Arc<Mutex<Fake>>) -> Vec<String> {
        std::mem::take(&mut f.lock().unwrap().log)
    }

    #[test]
    fn tunes_then_sends_what_was_asked_for() {
        let f = Fake::on("007010000");
        let (r, rx) = start(&f, true);
        assert_eq!(said(&rx), "+ Radio connected, 5.5 W, BK-IN on: Enter TRANSMITS");
        r.send(Do::Tune(14_025_100.0));
        assert_eq!(said(&rx), "N Radio on 14025.12 kHz");
        r.send(call(14_025_100.0));
        assert_eq!(said(&rx), "N Sending: SQ5TK   (Esc stops)");
        r.send(Do::Stop);
        drop(r);
        assert_eq!(log(&f), ["AI0", "FA014025120", "MD03", "FT0", "KS028", "KM5SQ5TK}", "KY05", "KY00", "TX0"]);
    }

    #[test]
    fn the_end_of_the_program_ends_the_transmission() {
        let f = Fake::on("014025020");
        let (r, rx) = start(&f, true);
        said(&rx);
        // Nothing of ours is on: the operator's own keying is let be.
        r.send(Do::Tune(14_025e3));
        said(&rx);
        drop(r);
        assert!(!log(&f).iter().any(|c| c.starts_with("KY") || c.starts_with("TX")));
        let (r, rx) = start(&f, true);
        said(&rx);
        r.send(call(14_025e3));
        said(&rx);
        drop(r);
        assert_eq!(log(&f)[3..], ["KY05", "KY00", "TX0"]);
    }

    /// Every reason not to transmit.
    #[test]
    fn does_not_send() {
        let try_it = |change: fn(&mut Fake), transmit: bool, d: Do, why: &str| {
            let f = Fake::on("014025020");
            {
                let mut f = f.lock().unwrap();
                (f.mode, f.ft) = ("3".into(), "0".into());
                change(&mut f);
            }
            let (r, rx) = start(&f, transmit);
            said(&rx);
            r.send(d);
            let s = said(&rx);
            assert!(s.starts_with("F Not sent") && s.contains(why), "{s}");
            drop(r);
            assert!(!log(&f).iter().any(|c| c.starts_with("KY")));
        };
        let c = || call(14_025e3);
        try_it(|_| {}, false, c(), "--transmit");
        try_it(|f| f.freq = "014026000".into(), true, c(), "t tunes it");
        try_it(|f| f.freq = "014350100".into(), true, call(14_350e3), "outside the contest");
        try_it(|f| f.freq = "014100100".into(), true, call(14_100e3), "beacons");
        try_it(|f| f.mode = "2".into(), true, c(), "not in CW");
        try_it(|f| f.ft = "1".into(), true, c(), "other receiver");
        try_it(|f| f.stubborn = true, true, c(), "CW memory 5 has \"R 5NN K\"");
        for text in ["", "SQ5TK;TX1", "5NN #", "SQ5TK}"] {
            try_it(|_| {}, true, Do::Send { text: text.into(), freq_hz: 14_025e3, secs: 1.0 }, "cannot be sent");
        }
    }

    #[test]
    fn says_when_only_the_sidetone_is_heard() {
        let f = Fake::on("014025020");
        (f.lock().unwrap().mode, f.lock().unwrap().ft, f.lock().unwrap().bi) = ("7".into(), "0".into(), "0".into());
        let (r, rx) = start(&f, true);
        assert!(said(&rx).ends_with("BK-IN off: sidetone only"));
        r.send(call(14_025e3));
        assert!(said(&rx).starts_with("N Sidetone only"));
        drop(r);
        // It is for the operator to switch on.
        assert!(!log(&f).iter().any(|c| c.starts_with("BI") || c.starts_with("PC")));
    }

    #[test]
    fn stops_a_transmission_that_does_not_end() {
        let f = Fake::on("014025020");
        (f.lock().unwrap().mode, f.lock().unwrap().ft, f.lock().unwrap().stuck) = ("3".into(), "0".into(), true);
        let (r, rx) = start(&f, true);
        said(&rx);
        r.send(Do::Send { text: "SQ5TK".into(), freq_hz: 14_025e3, secs: 0.1 });
        said(&rx);
        assert_eq!(said(&rx), "N The radio was still transmitting: stopped");
        assert_eq!(log(&f)[3..], ["KY05", "KY00", "TX0"]);
        drop(r);
    }

    #[test]
    fn nothing_waits_for_a_lost_radio() {
        let f = Fake::on("014025020");
        let (r, rx) = start(&f, true);
        said(&rx);
        f.lock().unwrap().gone = true;
        r.send(call(14_025e3));
        assert!(said(&rx).starts_with("F Not sent"));
        r.send(Do::Stop); // notices that the port is gone
        assert!(said(&rx).starts_with("- Radio"));
        r.send(call(14_025e3));
        assert_eq!(said(&rx), "F Not sent: no connection to the radio");
        log(&f);
        f.lock().unwrap().gone = false;
        loop {
            if said(&rx).starts_with("+") {
                break;
            }
        }
        drop(r);
        assert_eq!(log(&f), ["AI0"]);
    }

    #[test]
    fn another_radio_is_left_alone() {
        struct Other;
        impl Read for Other {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(ErrorKind::TimedOut.into())
            }
        }
        impl Write for Other {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let e = Cat { port: Box::new(Other) }.begin(&plan(true)).unwrap_err();
        assert!(e.to_string().contains("does not answer ID"));
    }
}
