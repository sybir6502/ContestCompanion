//! Words from the skimmer: live from `skimmer decode --words-port`, or from
//! a file written by `skimmer words`. One JSON object per line; a line with
//! the time alone says that the skimmer is alive.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::io::{BufRead, BufReader};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    /// When the word was handed out (unix time).
    pub t: f64,
    pub channel: u64,
    pub freq_hz: f64,
    pub snr_db: f32,
    /// Confidence of the least certain character.
    pub conf: f32,
    pub text: String,
    /// About how long after its end on the air it was handed out [s].
    pub late: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Word(Word),
    /// Nothing new, but time goes on.
    Time(f64),
}

impl Event {
    pub fn t(&self) -> f64 {
        match self {
            Event::Word(w) => w.t,
            Event::Time(t) => *t,
        }
    }
}

#[derive(Deserialize)]
struct Line {
    t: f64,
    #[serde(default)]
    ch: u64,
    #[serde(default)]
    hz: f64,
    #[serde(default)]
    snr: f32,
    #[serde(default)]
    conf: Option<f32>,
    #[serde(default)]
    late: Option<f64>,
    #[serde(default)]
    word: Option<String>,
}

pub fn parse(line: &str) -> Result<Event> {
    let l: Line = serde_json::from_str(line).with_context(|| format!("not a line of skimmer words: {line:?}"))?;
    Ok(match l.word {
        Some(text) => Event::Word(Word { t: l.t, channel: l.ch, freq_hz: l.hz, snr_db: l.snr, conf: l.conf.unwrap_or(1.0), text, late: DECODER + l.late.unwrap_or(0.3) }),
        None => Event::Time(l.t),
    })
}

/// The decoder needs this long to write a word; the skimmer's "late" counts
/// from then. Together the median is 1.5 s.
const DECODER: f64 = 1.2;

fn events(r: impl BufRead) -> impl Iterator<Item = Result<Event>> {
    r.lines().map(|l| parse(&l?))
}

pub fn file(path: &Path) -> Result<impl Iterator<Item = Result<Event>> + use<>> {
    let f = std::fs::File::open(path).with_context(|| path.display().to_string())?;
    Ok(events(BufReader::new(f)))
}

/// Connect to a skimmer. Silence for ten seconds counts as a lost connection.
pub fn connect(addr: &str) -> Result<impl Iterator<Item = Result<Event>> + use<>> {
    let a = addr.to_socket_addrs().with_context(|| addr.to_string())?.next().with_context(|| format!("{addr}: no address"))?;
    let s = TcpStream::connect_timeout(&a, Duration::from_secs(5)).with_context(|| addr.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    Ok(events(BufReader::new(s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_the_skimmer() {
        let w = parse(r#"{"t":1797689180.25,"ch":17,"hz":7014020,"snr":32,"wpm":30,"conf":0.97,"late":0.90,"word":"5NN"}"#).unwrap();
        let Event::Word(w) = w else { panic!("{w:?}") };
        assert_eq!((w.t, w.channel, w.freq_hz, w.snr_db, w.conf, w.text.as_str()), (1797689180.25, 17, 7_014_020.0, 32.0, 0.97, "5NN"));
        assert!((w.late - 2.1).abs() < 1e-6);
        assert_eq!(parse(r#"{"t":5.00}"#).unwrap(), Event::Time(5.0));
        assert!(parse("DX de SQ5TK").is_err());
    }

    #[test]
    fn reads_from_the_network() {
        use std::io::Write;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let server = std::thread::spawn(move || {
            l.accept().unwrap().0.write_all(b"{\"t\":1}\n{\"t\":2,\"ch\":1,\"hz\":7e6,\"word\":\"CQ\"}\n").unwrap();
        });
        let got: Vec<Event> = connect(&addr).unwrap().map(Result::unwrap).collect();
        server.join().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].t(), 2.0);
    }
}
