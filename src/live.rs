//! Taking part, with a screen and a few keys: the program shows whom to call
//! and what to answer, the operator sends it with the own key and says so
//! by a key press, or has the radio send it by that key press (`rig.rs`).
//! Every call and every log entry is the operator's.

mod ui;

use crate::copy::Copy;
use crate::cty::Cty;
use crate::feed::{Event, Word};
use crate::log::{self, Log};
use crate::practice::{Partner, Practice};
use crate::qso::{Qso, Reply, Say, State};
use crate::rank::{self, Choice, Outlook, Station};
use crate::report::Setup;
use crate::rig::{self, Do, Rig, Said};
use crate::rules::{Contest, Field, band};
use crate::serial::error_rate;
use crate::sound::{Cmd, Heard, Radio};
use anyhow::{Context, Result, bail};
use ratatui::crossterm::event::{self, KeyCode, KeyEventKind, KeyModifiers};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A word this close to the frequency of a station is from there [Hz]. Within a
/// minute the frequency of a channel moves by up to 70 Hz..
const SAME_HZ: f64 = 100.0;
/// After this silence a transmission is taken as over [s].
const OVER: f64 = 1.5;
/// The same when it has sent our call or 5NN, but not what has to follow:
/// that is probably on its way through the decoder [s].
const OVER_MORE_TO_COME: f64 = 2.5;
/// Without an answer for this long after our call, call again [s].
const NO_ANSWER: f64 = 5.0;
/// The radio needs this long to start [s].
const RADIO_STARTS: f64 = 0.3;
/// A key that is held down repeats faster than this [s].
const HELD: f64 = 0.2;
/// But it takes this long before it begins to repeat [s].
const FIRST_REPEAT: f64 = 0.7;

/// The contact being made.
struct Contact {
    call: String,
    freq_hz: f64,
    /// The skimmer that hears it.
    source: usize,
    /// As it was before the words below.
    qso: Qso,
    /// Words read since our last transmission.
    words: Vec<String>,
    last_word: f64,
    /// We have called at least once.
    called: bool,
    /// Our transmission ends then.
    until: f64,
    /// The last transmission and what was before it, for words of the
    /// station that the decoder hands out after we have started: when we
    /// started, the contact and the words then, what we sent.
    before: Option<(f64, Qso, Vec<String>, Say)>,
}

enum Typing {
    Exchange(String),
    Call(String),
}

pub struct Session<'a> {
    su: &'a Setup,
    copy: Copy<'a>,
    pub log: Log,
    path: PathBuf,
    /// Our exchange, unless it is a number.
    exchange: Option<String>,
    wpm: f64,
    list: Vec<Choice>,
    /// Running stations that are in the log already, by frequency.
    dupes: Vec<Station>,
    running: usize,
    next_list: f64,
    contact: Option<Contact>,
    /// The skimmers and whether we are connected; none when practising.
    links: Vec<(String, bool)>,
    /// When the last contact was logged: a second Enter picks nobody.
    logged: f64,
    /// Where the arrow keys are.
    mark: Option<Id>,
    typing: Option<Typing>,
    pub note: String,
    /// The stations we call are made up: what the recording has on their
    /// frequency then is not heard.
    practice: bool,
    /// What we have just sent, and until when.
    out: Option<(Say, f64)>,
    /// Our radio, if the program has one.
    rig: Option<Linked>,
    /// For the radio to do.
    orders: Vec<Do>,
    /// The last key, and when it came.
    last_key: (u8, f64),
    /// When Enter picked a station: still held down it must not call it.
    picked: f64,
}

struct Linked {
    transmit: bool,
    /// It has no sidetone: we make one.
    mute: bool,
    up: bool,
}

/// A station on the screen: its call and band.
type Id = (String, Option<usize>);

fn id(s: &Station) -> Id {
    (s.call.clone(), band(s.freq_hz))
}

/// Which of the skimmers a channel belongs to.
fn source(links: &[(String, bool)], channel: u64) -> usize {
    (channel % links.len().max(1) as u64) as usize
}

/// Of stations that two skimmers hear, the one of the better: the first,
/// unless another hears it much louder.
fn once_each(all: Vec<Station>, links: &[(String, bool)]) -> Vec<Station> {
    let mut v: Vec<Station> = Vec::new();
    for s in all {
        let rank = |s: &Station| s.snr_db as f64 - 6.0 * source(links, s.channel).min(1) as f64;
        match v.iter_mut().find(|x| links.len() > 1 && x.call == s.call && (x.freq_hz - s.freq_hz).abs() < 150.0) {
            Some(x) if rank(&s) > rank(x) => *x = s,
            Some(_) => {}
            None => v.push(s),
        }
    }
    v
}

fn words(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

impl<'a> Session<'a> {
    pub fn new(su: &'a Setup, path: PathBuf, exchange: Option<String>, wpm: f64) -> Result<Session<'a>> {
        let me = su.cty.lookup(&su.mycall).with_context(|| format!("{}: country unknown", su.mycall))?.clone();
        // What we send: a number, our zone, or what the operator says.
        let exchange = exchange.map(|x| x.to_uppercase()).or_else(|| su.contest.guess(&me, &su.mycall, &me));
        if exchange.is_none() && !su.contest.numbers(&me) {
            bail!("say what we send after the report: --exchange (province, power, DOK)");
        }
        let mut log = Log::new(su.contest, me.clone());
        if path.exists() {
            log.load(&su.cty, &path)?;
        }
        let copy = Copy::new(su.contest, me, &su.cty);
        Ok(Session { su, copy, log, path, exchange, wpm, list: Vec::new(), dupes: Vec::new(), running: 0, next_list: 0.0, contact: None, links: Vec::new(), logged: 0.0, mark: None, typing: None, note: String::new(), practice: false, out: None, rig: None, orders: Vec::new(), last_key: (0, 0.0), picked: 0.0 })
    }

    /// Our speed as the radio's keyer can have it. With `transmit` it is ours.
    pub fn speed_for_radio(&mut self, transmit: bool) -> u32 {
        let w = self.wpm.round().clamp(5.0, 60.0);
        if transmit {
            self.wpm = w;
        }
        w as u32
    }

    /// Whether a key press makes the radio send.
    fn transmits(&self) -> bool {
        self.rig.as_ref().is_some_and(|r| r.transmit)
    }

    fn sending(&self, now: f64) -> bool {
        self.contact.as_ref().is_some_and(|c| c.called && now < c.until)
    }

    /// What we have started to send did not go out, or not all of it: the
    /// contact is where it was before.
    fn unsent(&mut self, now: f64) {
        if let Some(c) = &mut self.contact
            && now < c.until
        {
            c.until = now;
            if let Some((_, qso, words, _)) = c.before.take() {
                (c.qso, c.words) = (qso, words);
            }
        }
    }

    fn cty(&self) -> &'a Cty {
        &self.su.cty
    }

    /// What we send in the next contact.
    fn my_exchange(&self) -> String {
        self.exchange.clone().unwrap_or_else(|| (self.log.qsos.len() + 1).to_string())
    }

    /// The same as it is sent: 7 as TT7.
    fn my_code(&self) -> String {
        match &self.exchange {
            Some(x) => x.clone(),
            None => format!("{:0>3}", self.my_exchange()).replace('0', "T"),
        }
    }

    /// What the station we work sends.
    fn field(&self) -> Option<Field> {
        self.su.contest.field(&self.log.me, self.cty().lookup(&self.contact.as_ref()?.call)?)
    }

    fn text(&self, say: Say) -> String {
        let (me, x) = (&self.su.mycall, self.my_code());
        match say {
            Say::Nothing => String::new(),
            Say::Call => me.clone(),
            Say::Report => format!("5NN {x}"),
            Say::CallReport => format!("{me} 5NN {x}"),
            Say::Exchange => format!("{x} {x}"),
            Say::AskExchange => self.field().map_or("NR?", Field::question).into(),
        }
    }

    pub fn event(&mut self, e: &Event) {
        self.copy.tick(e.t());
        if let Event::Word(w) = e {
            if self.practice && self.contact.as_ref().is_some_and(|c| c.called && (c.freq_hz - w.freq_hz).abs() < SAME_HZ) {
                return;
            }
            self.copy.feed(w);
            self.word(w);
        }
    }

    /// The station we call, as a made-up one would begin.
    fn partner(&self, now: f64) -> Option<Partner> {
        let c = self.contact.as_ref()?;
        let field = self.field()?;
        let exch = match self.copy.expects(&c.call, now) {
            Some(x) => Some(x.trim_start_matches('~').to_string()),
            None => self.su.contest.guess(&self.log.me, &c.call, self.cty().lookup(&c.call)?),
        };
        let snr_db = self.station(now).map_or(25.0, |s| s.snr_db);
        Some(Partner { me: self.su.mycall.clone(), call: c.call.clone(), freq_hz: c.freq_hz, snr_db, exch, my_exch: self.exchange.clone().unwrap_or_else(|| format!("{:0>3}", self.my_exchange())), field })
    }

    /// A word on the frequency of the contact.
    fn word(&mut self, w: &Word) {
        let Some(c) = &mut self.contact else { return };
        if (w.freq_hz - c.freq_hz).abs() > SAME_HZ || !c.called {
            return;
        }
        if w.channel != u64::MAX && source(&self.links, w.channel) != c.source {
            return;
        }
        let end = w.t - w.late;
        if end < c.until {
            // Ours, or the end of what we have answered already.
            if let Some((start, qso, before, say)) = &mut c.before
                && end <= *start
            {
                before.push(w.text.clone());
                let mut q = qso.clone();
                q.over(&words(before));
                q.sent(*say);
                c.qso = q;
            }
            return;
        }
        // Its contact with somebody else is over: what comes now is new.
        if matches!(w.text.as_str(), "TU" | "TEST" | "CQ" | "QRZ") {
            let mut q = c.qso.clone();
            let a = q.over(&words(&c.words));
            if a.say == Say::Nothing && a.sure && q.state == State::Called {
                (c.qso, c.words) = (q, Vec::new());
            }
        }
        c.words.push(w.text.clone());
        c.last_word = w.t;
    }

    /// Bring the list up to date, not while a station is being worked.
    pub fn refresh(&mut self, now: f64) {
        if self.contact.is_some() || now < self.next_list {
            return;
        }
        self.next_list = now + self.su.every.max(1.0);
        let done = self.su.contest.minutes(now).zip(self.su.contest.length()).map_or(0.0, |(m, long)| m / long);
        let o = Outlook { goal_points: self.su.goal_points, goal_mults: self.su.goal_mults, done };
        let st = self.stations(now);
        self.running = st.len();
        self.list = rank::rank(&st, &self.log, self.cty(), &o, now);
        // The station the operator listens to stays in sight while it runs.
        if let Some(i) = self.list.iter().position(|c| Some(id(&c.station)) == self.mark).filter(|i| *i > 8) {
            self.list.swap(8, i);
        }
        self.list.truncate(9);
        self.dupes = st.into_iter().filter(|s| self.su.contest.allows(s.freq_hz) && self.log.is_dupe(now, s.freq_hz, &s.call)).collect();
        self.dupes.sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz));
        self.mark = self.shown().get(self.selected()).map(|s| id(s));
    }

    /// The stations as they are on the screen, those in the log last.
    fn shown(&self) -> Vec<&Station> {
        self.list.iter().map(|c| &c.station).chain(&self.dupes).collect()
    }

    fn stations(&self, now: f64) -> Vec<Station> {
        once_each(self.copy.stations(now), &self.links)
    }

    fn station(&self, now: f64) -> Option<Station> {
        let c = self.contact.as_ref()?;
        self.copy.stations(now).into_iter().find(|s| source(&self.links, s.channel) == c.source && s.call == c.call && (s.freq_hz - c.freq_hz).abs() < SAME_HZ)
    }

    /// What to do now, and whether it can be done without waiting for more.
    pub fn advice(&self, now: f64) -> Option<(Reply, Qso, bool)> {
        let c = self.contact.as_ref()?;
        let say = |say, sure, why| Reply { say, sure, why };
        let mut q = c.qso.clone();
        if !c.called {
            let busy = self.station(now).is_some_and(|s| s.reports > 0 && now - s.phase_t < 15.0);
            let a = if busy { say(Say::Nothing, true, "it is in a contact, wait for TU") } else { say(Say::Call, true, "call it when it listens") };
            return Some((a, q, true));
        }
        if now < c.until {
            return Some((say(Say::Nothing, true, "you are sending"), q, true));
        }
        if c.words.is_empty() {
            let late = now - c.until > NO_ANSWER;
            let a = match q.state {
                State::Done | State::Dupe => q.over(&[]),
                _ if !late => say(Say::Nothing, true, "listening"),
                State::Called => say(Say::Call, true, "no answer"),
                State::Asked => say(Say::AskExchange, false, "no answer"),
                State::Reported => q.over(&[]),
            };
            return Some((a, q, true));
        }
        let a = q.over(&words(&c.words));
        let called = || c.words.concat().contains(&self.su.mycall);
        let more = (a.say == Say::AskExchange && q.got.is_none()) || (a.say == Say::Call && q.state == State::Called && called());
        let silence = if more { OVER_MORE_TO_COME } else { OVER };
        let ready = now - c.last_word > silence || (a.say == Say::Report && a.sure) || q.state == State::Done;
        Some((a, q, ready))
    }

    fn start(&mut self, s: &Station, now: f64) {
        let Some(field) = self.cty().lookup(&s.call).and_then(|p| self.su.contest.field(&self.log.me, p)) else {
            self.note = format!("{} does not count in this contest", s.call);
            return;
        };
        let p = self.cty().lookup(&s.call);
        let zones = p.map(|p| self.su.contest.allowed(&self.log.me, self.cty(), &s.call, p)).unwrap_or_default();
        let mut qso = Qso::new(&self.su.mycall, &s.call, &self.my_exchange(), field, self.copy.exchange(&s.call)).allow(zones);
        if field == Field::Serial {
            qso = qso.numbers(self.copy.forecast(&s.call, now), error_rate(s.snr_db));
        }
        self.contact = Some(Contact { call: s.call.clone(), freq_hz: s.freq_hz, source: source(&self.links, s.channel), qso, words: Vec::new(), last_word: 0.0, called: false, until: 0.0, before: None });
        self.note.clear();
        self.tune(now);
    }

    /// The radio to the station we work.
    fn tune(&mut self, now: f64) {
        if self.transmits() && self.sending(now) {
            self.unsent(now); // tuning ends it
        }
        if let (Some(_), Some(c)) = (&self.rig, &self.contact) {
            self.orders.push(Do::Tune(c.freq_hz));
        }
    }

    /// The operator has started to send this.
    fn sent(&mut self, say: Say, now: f64) {
        let units = crate::serial::length(&self.text(say));
        let radio = self.transmits();
        if radio && self.sending(now) {
            self.note = "Still sending: Esc stops it".into();
            return;
        }
        let Some(c) = &mut self.contact else { return };
        if c.called {
            let mut q = c.qso.clone();
            if !c.words.is_empty() {
                q.over(&words(&c.words));
            }
            // Closed too early, as it turns out.
            if q.state == State::Done && say != Say::Nothing {
                q.state = State::Reported;
            }
            c.before = Some((now, std::mem::replace(&mut c.qso, q), std::mem::take(&mut c.words), say));
        }
        if c.qso.state == State::Called && c.qso.got.is_none() {
            c.qso.renumber(self.copy.forecast(&c.call, now));
        }
        c.words.clear();
        c.qso.sent(say);
        c.called = true;
        let secs = units as f64 * 1.2 / self.wpm;
        c.until = now + secs;
        if radio {
            c.until += RADIO_STARTS;
            let freq_hz = c.freq_hz;
            self.orders.push(Do::Send { text: self.text(say), freq_hz, secs });
        }
        let Some(c) = &self.contact else { return };
        self.out = Some((say, c.until));
    }

    /// Log the contact. The operator asks for it.
    fn enter(&mut self, now: f64) -> Result<()> {
        let Some((_, q, _)) = self.advice(now) else { return Ok(()) };
        let c = self.contact.as_ref().expect("advice needs one");
        let Some(rcvd) = q.exchange().map(str::to_string) else {
            self.note = "its exchange is missing: e to type it, a to ask".into();
            return Ok(());
        };
        let q = log::Qso { t: now, freq_hz: c.freq_hz, call: c.call.clone(), sent: self.my_exchange(), rcvd };
        self.note = format!("Logged: {} sent {} received {}", q.call, q.sent, q.rcvd);
        self.log.add(self.cty(), q);
        self.logged = now;
        self.mark = None; // on to the best of the others
        self.contact = None;
        self.next_list = 0.0;
        self.save()
    }

    fn save(&self) -> Result<()> {
        self.log.save(&self.path, &self.su.mycall)
    }

    /// One key; false to end the program.
    pub fn key(&mut self, k: u8, now: f64) -> Result<bool> {
        if k == 3 {
            return Ok(false);
        }
        let held = std::mem::replace(&mut self.last_key, (k, now));
        // One transmission for each time a key is pressed.
        if self.transmits() && k != 127 && k != UP && k != DOWN && self.typing.is_none() && held.0 == k && now - held.1 < HELD {
            return Ok(true);
        }
        // Before anything else Esc means it.
        if k == 27 && self.transmits() {
            self.orders.push(Do::Stop);
            if self.sending(now) {
                self.unsent(now);
                self.note = "Stopped".into();
                return Ok(true);
            }
        }
        if let Some(t) = &mut self.typing {
            let (Typing::Exchange(s) | Typing::Call(s)) = t;
            match k {
                b'\r' | b'\n' => self.typed(now),
                8 | 127 => drop(s.pop()),
                27 => self.typing = None,
                _ if (k.is_ascii_alphanumeric() || k == b'/') && s.len() < 12 => s.push(k.to_ascii_uppercase() as char),
                _ => {}
            }
            return Ok(true);
        }
        if k == b'/' {
            self.typing = Some(Typing::Call(String::new()));
            return Ok(true);
        }
        if self.contact.is_none() {
            match k {
                UP | DOWN => self.select(k == DOWN),
                b'\r' | b'\n' if now - self.logged < 1.0 => {}
                b'1'..=b'9' | b'\r' | b'\n' => {
                    let i = if k.is_ascii_digit() { (k - b'1') as usize } else { self.selected() };
                    if let Some(c) = self.list.get(i) {
                        let s = c.station.clone();
                        self.mark = Some(id(&s));
                        self.start(&s, now);
                        self.picked = if k.is_ascii_digit() { 0.0 } else { now };
                    } else if let Some(s) = self.shown().get(i).filter(|_| !k.is_ascii_digit()).map(|s| s.call.clone()) {
                        self.note = format!("DUPE: {s} is in the log already");
                    }
                }
                b'u' => {
                    if let Some(q) = self.log.undo(self.cty()) {
                        self.note = format!("Removed from the log: {} {}", q.call, q.rcvd);
                        self.next_list = 0.0;
                        self.save()?;
                    }
                }
                _ => {}
            }
            return Ok(true);
        }
        match k {
            b'\r' | b'\n' if self.transmits() && now - self.picked < FIRST_REPEAT => {}
            b'\r' | b'\n' | b' ' => {
                if let Some((a, q, _)) = self.advice(now) {
                    match a.say {
                        // Space only ever says "sent".
                        _ if q.state == State::Done && k != b' ' => self.enter(now)?,
                        Say::Nothing => {}
                        say => self.sent(say, now),
                    }
                }
            }
            b'c' => self.sent(Say::Call, now),
            b'r' => self.sent(Say::Report, now),
            b'b' => self.sent(Say::CallReport, now),
            b'n' => self.sent(Say::Exchange, now),
            b'a' => self.sent(Say::AskExchange, now),
            b'l' => self.enter(now)?,
            b'e' => self.typing = Some(Typing::Exchange(String::new())),
            b't' if self.rig.is_some() => self.tune(now),
            b'x' | 27 => {
                if self.transmits() && self.sending(now) {
                    self.orders.push(Do::Stop);
                }
                self.contact = None;
                self.next_list = 0.0;
                self.note = "Left without a log entry".into();
            }
            _ => {}
        }
        Ok(true)
    }

    fn typed(&mut self, now: f64) {
        match self.typing.take() {
            Some(Typing::Exchange(s)) => {
                let Some(c) = &mut self.contact else { return };
                let done = c.qso.type_exchange(&s);
                // The words before must not change it any more.
                if done {
                    c.before = None;
                    self.note = format!("Its exchange: {s}");
                } else {
                    self.note = format!("{s:?} cannot be its exchange");
                }
            }
            // On the band where it still counts, if it is heard on two.
            Some(Typing::Call(s)) => match self.stations(now).iter().filter(|x| x.call == s).min_by_key(|x| self.log.is_dupe(now, x.freq_hz, &s)) {
                Some(x) => {
                    if self.log.is_dupe(now, x.freq_hz, &s) {
                        self.contact = None;
                        self.note = format!("{s} is in the log already");
                    } else {
                        self.start(x, now);
                    }
                }
                None => self.note = format!("{s} is not heard now"),
            },
            None => {}
        }
    }

    fn rig_said(&mut self, x: Said, now: f64) {
        self.note = match x {
            Said::Note(n) => n,
            Said::Failed(n) => {
                self.unsent(now);
                n
            }
            Said::Link(up, n) => {
                if let Some(r) = &mut self.rig {
                    r.up = up;
                }
                n
            }
        };
    }

    /// The station the arrows are on. The list moves under them, so they
    /// hold on to the call.
    fn selected(&self) -> usize {
        self.shown().iter().position(|s| Some(id(s)) == self.mark).unwrap_or(0)
    }

    /// The station to listen to: the one of
    /// the contact, else the one the arrows are on.
    fn listening(&self) -> Option<Heard<'_>> {
        match &self.contact {
            Some(c) => Some(Heard { call: &c.call, freq_hz: c.freq_hz, source: c.source, worked: true }),
            None => self.shown().get(self.selected()).map(|s| Heard { call: &s.call, freq_hz: s.freq_hz, source: source(&self.links, s.channel), worked: false }),
        }
    }

    fn select(&mut self, down: bool) {
        let i = self.selected();
        let i = if down { (i + 1).min((self.list.len() + self.dupes.len()).saturating_sub(1)) } else { i.saturating_sub(1) };
        self.mark = self.shown().get(i).map(|s| id(s));
    }
}

/// Where the log goes unless told otherwise: on with the one of the last two
/// days, or a new one.
pub fn log_path(contest: Contest, practice: bool, now: f64) -> Result<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("HOME").context("no HOME: say --log")?).join(".local/share/contest-companion");
    std::fs::create_dir_all(&dir).with_context(|| dir.display().to_string())?;
    let name = contest.id();
    if practice {
        // A new one every time, never the log of a real contest.
        return Ok(dir.join(format!("practice-{name}-{now:.0}.jsonl")));
    }
    Ok(recent(&dir, name).unwrap_or_else(|| dir.join(format!("{name}-{}.jsonl", log::utc(now).0))))
}

fn recent(dir: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|f| f.file_name().to_string_lossy().starts_with(&format!("{name}-")) && f.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .filter(|f| f.0.elapsed().is_ok_and(|e| e < Duration::from_secs(48 * 3600)))
        .max()
        .map(|f| f.1)
}

/// The terminal as it was before, also after an error.
struct Screen(ratatui::DefaultTerminal);

impl Drop for Screen {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

/// Arrow keys, next to the characters.
const UP: u8 = 0x80;
const DOWN: u8 = 0x81;

/// A key as `Session::key` takes it.
fn code(e: event::Event) -> Option<u8> {
    let event::Event::Key(k) = e else { return None };
    if k.kind == KeyEventKind::Release {
        return None;
    }
    match k.code {
        KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => Some(3),
        KeyCode::Char(_) if k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => None,
        KeyCode::Char(c) => u8::try_from(c).ok().filter(u8::is_ascii),
        KeyCode::Enter => Some(b'\r'),
        KeyCode::Esc => Some(27),
        KeyCode::Backspace => Some(127),
        KeyCode::Up => Some(UP),
        KeyCode::Down => Some(DOWN),
        _ => None,
    }
}

enum In {
    Feed(Event),
    /// A skimmer is connected or lost.
    Link(usize, bool, String),
    Note(String),
    Rig(Said),
    Key(u8),
}

fn clock_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Words of skimmer `i` of `n`.
fn listen(addr: String, i: usize, n: usize, tx: mpsc::Sender<In>) {
    loop {
        let note = match crate::feed::connect(&addr) {
            Ok(events) => {
                let _ = tx.send(In::Link(i, true, format!("{addr}: connected")));
                for mut e in events.map_while(Result::ok) {
                    // The clocks of the skimmers may differ: ours counts. A
                    // word is sent as soon as it is handed out.
                    let t = clock_now();
                    match &mut e {
                        Event::Word(w) => (w.t, w.channel) = (t, w.channel * n as u64 + i as u64),
                        Event::Time(x) => *x = t,
                    }
                    if tx.send(In::Feed(e)).is_err() {
                        return;
                    }
                }
                format!("{addr}: connection lost, trying again")
            }
            Err(e) => format!("{e:#}, trying again"),
        };
        if tx.send(In::Link(i, false, note)).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

/// Words from a file at the speed they came: what was before `skip` minutes
/// at once, so that the stations are known already.
fn play(path: &Path, skip: f64, tx: mpsc::Sender<In>) -> Result<()> {
    let mut start: Option<(f64, Instant)> = None;
    let mut first = None;
    for e in crate::feed::file(path)? {
        let e = e?;
        let t = e.t();
        let from = *first.get_or_insert(t) + 60.0 * skip;
        if t < from - 600.0 {
            continue;
        }
        if t > from {
            let (t0, i) = *start.get_or_insert_with(|| (t, Instant::now()));
            std::thread::sleep(Duration::from_secs_f64((t - t0 - i.elapsed().as_secs_f64()).max(0.0)));
        }
        if tx.send(In::Feed(e)).is_err() {
            return Ok(());
        }
    }
    let _ = tx.send(In::Note("End of the recording".into()));
    // The screen stays until the operator ends it.
    std::thread::park();
    Ok(())
}

/// Where the words come from.
pub enum Source {
    Skimmers(Vec<String>),
    /// Words of a recording, from this minute on.
    File(PathBuf, f64),
}

/// On a terminal: the screen and the keys. Else only the list, now and then.
pub fn run(from: Source, mut s: Session, mut practice: Option<Practice>, mut radio: Option<Radio>, rig: Option<(String, rig::Kind, Option<u32>, rig::Plan)>) -> Result<()> {
    let (tx, rx) = mpsc::channel();
    let feed = tx.clone();
    match from {
        Source::Skimmers(all) => {
            s.links = all.iter().map(|a| (a.clone(), false)).collect();
            s.copy.several = all.len() > 1;
            for (i, a) in all.iter().cloned().enumerate() {
                let (feed, n) = (feed.clone(), all.len());
                std::thread::spawn(move || listen(a, i, n, feed));
            }
        }
        Source::File(p, skip) => {
            std::thread::spawn(move || {
                if let Err(e) = play(&p, skip, feed.clone()) {
                    let _ = feed.send(In::Note(format!("{e:#}")));
                    std::thread::park();
                }
            });
        }
    }
    s.practice = practice.is_some();
    let full = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let mut screen = if full { Some(Screen(ratatui::try_init()?)) } else { None };
    // It has to end before the screen does, with what it sends.
    let rig = match rig {
        Some((path, kind, baud, plan)) if full => {
            s.rig = Some(Linked { transmit: plan.transmit, mute: rig::is_skimmer(&path), up: false });
            let say = tx.clone();
            Some(Rig::new(move || rig::connect(&path, kind, baud), plan, move |x| drop(say.send(In::Rig(x)))))
        }
        Some(_) => bail!("--rig needs a terminal: every transmission is a key press"),
        None => None,
    };
    if full {
        std::thread::spawn(move || {
            while let Ok(e) = event::read() {
                if let Some(k) = code(e)
                    && tx.send(In::Key(k)).is_err()
                {
                    return;
                }
            }
        });
    } else {
        drop(tx);
    }
    // The skimmer's clock, going on between its lines.
    let mut clock: Option<(f64, Instant)> = None;
    let mut drawn = Instant::now();
    let mut next = 0.0;
    loop {
        let mut touched = false;
        let got = rx.recv_timeout(Duration::from_millis(100));
        let now = clock.map_or(0.0, |(t, i)| t + i.elapsed().as_secs_f64());
        match got {
            Ok(In::Feed(e)) => {
                clock = Some((e.t(), Instant::now()));
                match (e, &mut practice) {
                    (Event::Word(w), Some(p)) => p.renumber(w).into_iter().for_each(|w| s.event(&Event::Word(w))),
                    (e, _) => s.event(&e),
                }
            }
            Ok(In::Link(i, up, n)) => {
                s.links[i].1 = up;
                if full { s.note = n } else { eprintln!("{n}") }
            }
            Ok(In::Note(n)) if full => s.note = n,
            Ok(In::Note(n)) => eprintln!("{n}"),
            Ok(In::Rig(x)) => {
                touched = true;
                if let (Said::Failed(_), Some(r)) = (&x, &radio) {
                    r.send(Cmd::Hush);
                }
                s.rig_said(x, now);
            }
            Ok(In::Key(k)) => {
                touched = true;
                if !s.key(k, now)? {
                    return Ok(());
                }
                for d in s.orders.drain(..) {
                    if let (Do::Stop, Some(r)) = (&d, &radio) {
                        r.send(Cmd::Hush);
                    }
                    if let Some(r) = &rig {
                        r.send(d);
                    }
                }
                if let Some(p) = &mut practice {
                    if let Some((say, until)) = s.out.take() {
                        p.sent(say, &s.text(say), s.wpm, now, until, || s.partner(now));
                    }
                } else if let Some((say, until)) = s.out.take()
                    && let Some(r) = &radio
                {
                    r.send(Cmd::Quiet(until - now));
                    if s.rig.as_ref().is_some_and(|r| r.mute && r.transmit) {
                        r.send(Cmd::Send { text: s.text(say), wpm: s.wpm, ours: true, after: RADIO_STARTS });
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        }
        let now = clock.map_or(0.0, |(t, i)| t + i.elapsed().as_secs_f64());
        for w in practice.iter_mut().flat_map(|p| p.poll(now)) {
            s.word(&w);
        }
        if let Some(Screen(term)) = &mut screen {
            if touched || drawn.elapsed() > Duration::from_millis(200) {
                drawn = Instant::now();
                s.refresh(now);
                term.draw(|f| s.draw(f, now))?;
                if let Some(p) = &mut practice {
                    p.listen(s.listening(), now);
                }
                if let Some(r) = &mut radio {
                    r.listen(s.listening(), false, now);
                    if let Some(n) = r.status.as_ref().and_then(|x| x.take()) {
                        s.note = n;
                    }
                }
            }
        } else if s.su.every > 0.0 && clock.is_some() && now >= next {
            next = now + s.su.every;
            s.next_list = 0.0;
            s.refresh(now);
            println!("--- {} UTC, {} stations running", log::utc_hms(now), s.running);
            crate::report::table(&s.list, &s.copy, now, &mut std::io::stdout().lock())?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cty::SAMPLE;

    const T0: f64 = 86400.0 * 20_000.0 + 19.75 * 3600.0; // 1945 UTC

    struct Air<'a> {
        s: Session<'a>,
        t: f64,
    }

    impl Air<'_> {
        fn hear(&mut self, text: &str) {
            for w in text.split(' ') {
                self.t += 0.8;
                self.s.event(&Event::Word(Word { t: self.t, channel: 1, freq_hz: 7_020e3, snr_db: 30.0, conf: 1.0, text: w.into(), late: 0.5 }));
            }
        }
        fn wait(&mut self, dt: f64) {
            self.t += dt;
            self.s.event(&Event::Time(self.t));
            self.s.refresh(self.t);
        }
        fn key(&mut self, k: u8) {
            assert!(self.s.key(k, self.t).unwrap());
        }
        fn screen(&self, width: u16) -> String {
            let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 24)).unwrap();
            t.draw(|f| self.s.draw(f, self.t)).unwrap();
            t.backend().to_string()
        }
        fn say(&self) -> (Say, bool) {
            let (a, _, ready) = self.s.advice(self.t).unwrap();
            (a.say, ready)
        }
    }

    fn setup() -> Setup {
        Setup { contest: Contest::built_in("ttc"), cty: Cty::parse(SAMPLE), me: Cty::parse(SAMPLE).lookup("SQ5TK").unwrap().clone(), mycall: "SQ5TK".into(), goal_points: 100.0, goal_mults: 30.0, every: 1.0 }
    }

    fn with(name: &str, f: impl FnOnce(&mut Air)) {
        let su = setup();
        let p = std::env::temp_dir().join(format!("cc-live-{name}-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let mut a = Air { s: Session::new(&su, p.clone(), None, 30.0).unwrap(), t: T0 };
        a.hear("TEST DL1A DL1A TEST DL1A DL1A SP4Z 5NN T45 5NN T12 TU DL1A TEST");
        a.wait(2.0);
        assert_eq!(a.s.list[0].station.call, "DL1A");
        f(&mut a);
        for x in ["jsonl", "cbr"] {
            let _ = std::fs::remove_file(p.with_extension(x));
        }
    }

    #[test]
    fn a_key_press_is_one_transmission() {
        with("radio", |a| {
            let orders = |a: &mut Air| -> Vec<String> {
                a.s.orders.drain(..).map(|d| match d {
                    Do::Tune(hz) => format!("tune {hz}"),
                    Do::Send { text, .. } => text,
                    Do::Stop => "stop".into(),
                }).collect()
            };
            a.s.rig = Some(Linked { transmit: true, mute: false, up: true });
            a.key(b'1');
            assert_eq!(orders(a), ["tune 7020000"]);
            // Held down: once, also after the end of the transmission.
            for _ in 0..200 {
                a.key(b'c');
                a.t += 0.03;
            }
            assert_eq!(orders(a), ["SQ5TK"]);
            a.wait(1.0);
            a.key(b'c');
            a.t += 0.5;
            a.key(b'r'); // still sending
            assert_eq!(orders(a), ["SQ5TK"]);
            a.key(27); // stops, and stays with the station
            assert_eq!(orders(a), ["stop"]);
            assert!(a.s.contact.is_some());
            assert_eq!(a.say().0, Say::Nothing); // listening
            a.t += 0.5;
            a.hear("SQ5TK 5NN T46");
            assert_eq!(a.say(), (Say::Report, true));
            // The radio did not do it: the answer is not forgotten.
            a.key(b'\r');
            assert_eq!(orders(a), ["5NN TT1"]);
            a.s.rig_said(Said::Failed("Not sent".into()), a.t);
            assert_eq!(a.say(), (Say::Report, true));
            a.t += 0.5;
            a.key(b'\r');
            a.t += 0.5;
            a.key(b'x'); // leaves it, and the radio stops
            assert_eq!(orders(a), ["5NN TT1", "stop"]);
            assert!(a.s.contact.is_none());
        });
    }

    #[test]
    fn enter_held_down_does_not_call() {
        with("held", |a| {
            a.s.rig = Some(Linked { transmit: true, mute: false, up: true });
            a.key(b'\r');
            a.t += 0.5;
            for _ in 0..50 {
                a.key(b'\r');
                a.t += 0.03;
            }
            assert!(matches!(a.s.orders[..], [Do::Tune(_)]));
            a.t += 0.5;
            a.key(b'\r');
            assert!(matches!(a.s.orders[..], [_, Do::Send { .. }]));
        });
    }

    #[test]
    fn without_transmit_the_radio_is_only_tuned() {
        with("tuned", |a| {
            a.s.rig = Some(Linked { transmit: false, mute: false, up: true });
            for k in [b'1', b'c', b'r', 27, 27] {
                a.key(k);
            }
            assert!(matches!(a.s.orders[..], [Do::Tune(_)]));
        });
    }

    #[test]
    fn a_contact_from_the_list_to_the_log() {
        with("plain", |a| {
            a.key(b'1');
            assert_eq!(a.say(), (Say::Call, true));
            a.key(b'\r');
            assert_eq!(a.say().0, Say::Nothing); // sending
            a.wait(3.0);
            a.hear("SQ5TK");
            assert!(!a.say().1); // more may follow
            a.hear("5NN");
            a.wait(1.6);
            assert_eq!(a.say(), (Say::AskExchange, false)); // not yet
            a.hear("T46");
            assert_eq!(a.say(), (Say::Report, true));
            assert!(a.screen(120).contains("SEND  5NN TT1"));
            a.key(b'\r');
            a.wait(4.0);
            a.hear("TU DL1A");
            assert!(a.screen(120).contains("Enter to log"));
            assert!(a.s.log.qsos.is_empty()); // only when the operator says so
            a.key(b'\r');
            let q = &a.s.log.qsos[0];
            assert_eq!((q.call.as_str(), q.sent.as_str(), q.rcvd.as_str()), ("DL1A", "1", "46"));
            a.wait(2.0);
            assert!(a.s.list.is_empty() && a.s.path.exists());
            // Still there, marked, to be listened to but not worked.
            let line = a.screen(120).lines().find(|l| l.contains("DL1A") && l.contains("7020.0")).unwrap().to_string();
            assert!(line.contains("DUPE"), "{line}");
            assert_eq!(a.s.listening().unwrap().call, "DL1A");
            a.key(b'\r');
            assert!(a.s.contact.is_none() && a.s.note.starts_with("DUPE"));
            a.key(b'u');
            assert!(a.s.log.qsos.is_empty());
        });
    }

    #[test]
    fn the_operator_is_faster_than_the_decoder() {
        with("fast", |a| {
            a.key(b'1');
            a.key(b'\r');
            a.wait(3.0);
            a.hear("SQ5TK 5NN");
            // The number has been sent, but not handed out yet.
            a.t += 0.6;
            a.key(b'r');
            let c = |a: &Air| a.s.contact.as_ref().unwrap().qso.got.clone();
            assert_eq!(c(a), None);
            let w = Word { t: a.t + 0.5, channel: 1, freq_hz: 7_020e3, snr_db: 30.0, conf: 1.0, text: "T46".into(), late: 0.9 };
            a.s.event(&Event::Word(w));
            assert_eq!(c(a).as_deref(), Some("46"));
            // Our own signal is not the station's.
            a.t += 1.0;
            a.hear("5NN");
            assert!(a.s.contact.as_ref().unwrap().words.is_empty());
        });
    }

    #[test]
    fn another_station_goes_first() {
        with("other", |a| {
            a.key(b'1');
            a.key(b'\r');
            a.wait(3.0);
            a.hear("SP4Z 5NN T46");
            a.wait(1.6);
            assert_eq!(a.say(), (Say::Nothing, true));
            a.hear("TU DL1A");
            a.wait(1.6);
            assert_eq!(a.say(), (Say::Call, true));
            a.key(b'\r');
            a.wait(3.0);
            a.hear("SQ5?");
            a.wait(1.6);
            assert_eq!(a.say(), (Say::Call, true));
            a.key(b'\r');
            a.wait(3.0);
            a.hear("SQ5TK 5NN T47");
            a.key(b'\r');
            a.wait(4.0);
            a.hear("TU");
            a.key(b'l');
            assert_eq!(a.s.log.qsos[0].rcvd, "47");
        });
    }

    #[test]
    fn two_skimmers() {
        with("two", |a| {
            a.s.links = vec![("a".into(), true), ("b".into(), true)];
            a.s.copy.several = true;
            // The same station on both (channels 2 and 3), 10 dB louder on
            // the second, which reads its number too.
            for w in "TEST 9A1A 9A1A TEST 9A1A 9A1A DL1A 5NN 022 TU 9A1A".split(' ') {
                a.t += 0.8;
                for (channel, snr_db) in [(2, 20.0), (3, 30.0)] {
                    a.s.event(&Event::Word(Word { t: a.t, channel, freq_hz: 7_030e3, snr_db, conf: 1.0, text: w.into(), late: 0.5 }));
                }
            }
            a.wait(2.0);
            assert_eq!(a.s.copy.readings["9A1A"].len(), 1);
            assert_eq!(a.s.list.iter().filter(|c| c.station.call == "9A1A").count(), 1);
            for k in b"/9a1a\r" {
                a.key(*k);
            }
            assert_eq!(a.s.listening().unwrap().source, 1);
            a.key(b'\r');
            a.wait(3.0);
            // Only the words of that one count.
            for channel in [2, 3] {
                a.s.event(&Event::Word(Word { t: a.t, channel, freq_hz: 7_030e3, snr_db: 30.0, conf: 1.0, text: "SQ5TK".into(), late: 0.5 }));
            }
            assert_eq!(a.s.contact.as_ref().unwrap().words, ["SQ5TK"]);
        });
    }

    #[test]
    fn listens_to_the_marked_station() {
        with("marked", |a| {
            let at = |a: &Air| a.s.listening().map(|l| (l.call.to_string(), l.worked));
            assert_eq!(at(a), Some(("DL1A".into(), false)));
            for w in "TEST 9A1A 9A1A TEST 9A1A 9A1A".split(' ') {
                a.t += 0.8;
                a.s.event(&Event::Word(Word { t: a.t, channel: 2, freq_hz: 7_030e3, snr_db: 45.0, conf: 1.0, text: w.into(), late: 0.5 }));
            }
            a.wait(2.0);
            // Whatever the order now, the mark stays until it is moved.
            assert_eq!((a.s.list.len(), at(a)), (2, Some(("DL1A".into(), false))));
            let up = a.s.selected() == 1;
            a.key(if up { UP } else { DOWN });
            assert_eq!(at(a), Some(("9A1A".into(), false)));
            a.key(b'\r');
            assert_eq!(at(a), Some(("9A1A".into(), true)));
        });
    }

    #[test]
    fn fits_the_terminal() {
        with("sizes", |a| {
            assert!(a.screen(120).contains("pick a station") && a.screen(80).contains("DL1A"));
            a.key(DOWN);
            a.key(b'\r');
            assert!(a.screen(120).contains("Stations") && !a.screen(80).contains("Stations"));
            for w in [80, 120] {
                assert!(a.screen(w).contains("SEND  SQ5TK") && a.screen(w).contains("leave"), "{}", a.screen(w));
            }
            a.screen(10); // too small, but no crash
        });
    }

    #[test]
    fn typing_the_exchange_and_leaving() {
        with("type", |a| {
            a.key(b'1');
            a.key(b'l');
            assert!(a.s.log.qsos.is_empty()); // nothing received yet
            for k in b"e5\x7f49\r" {
                a.key(*k);
            }
            a.key(b'l');
            assert_eq!(a.s.log.qsos[0].rcvd, "49");
            for k in b"/dl1a\r" {
                a.key(*k);
            }
            assert!(a.s.contact.is_none() && a.s.note.contains("already"));
        });
    }
}
