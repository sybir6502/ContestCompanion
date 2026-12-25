//! Listening to a station on the air through a skimmer (`--audio-port`): it
//! sends the I/Q samples around the frequency asked for. With several
//! skimmers the one that hears the station is used.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Samples kept in stock, so that the network may be late [s].
const STOCK: f64 = 0.12;

#[derive(Default)]
struct Line {
    /// Skimmer and frequency wanted [Hz], 0 for none.
    want: (usize, u32),
    rate: f64,
    iq: VecDeque<[f32; 2]>,
    /// News for the operator.
    status: Option<String>,
}

pub struct Net {
    line: Arc<Mutex<Line>>,
    flowing: bool,
    /// Between the first sample in stock and the next, 0..1.
    pos: f64,
}

/// For the screen: what is wrong with the sound, once.
#[derive(Clone)]
pub struct Status(Arc<Mutex<Line>>);

impl Status {
    pub fn take(&self) -> Option<String> {
        self.0.lock().unwrap().status.take()
    }
}

impl Net {
    pub fn new(addrs: Vec<String>) -> Net {
        let line: Arc<Mutex<Line>> = Arc::default();
        for (i, a) in addrs.into_iter().enumerate() {
            let line = Arc::downgrade(&line);
            std::thread::spawn(move || {
                let mut told = false;
                while let Some(l) = line.upgrade() {
                    let hz = wanted(&l, i);
                    if hz == 0 {
                        drop(l);
                        std::thread::sleep(Duration::from_millis(20));
                        continue;
                    }
                    // Back here when another skimmer is to be heard.
                    if let Err(e) = receive(&a, i, &l) {
                        if !std::mem::replace(&mut told, true) {
                            l.lock().unwrap().status = Some(format!("No sound from {a}: {e} (skimmer with --audio-port?)"));
                        }
                        drop(l);
                        std::thread::sleep(Duration::from_secs(2));
                    } else {
                        told = false;
                    }
                }
            });
        }
        Net { line, flowing: false, pos: 0.0 }
    }

    pub fn status(&self) -> Status {
        Status(self.line.clone())
    }

    pub fn tune(&mut self, to: Option<(usize, f64)>) {
        let mut l = self.line.lock().unwrap();
        l.want = to.map_or((0, 0), |(i, hz)| (i, hz.round() as u32));
        l.iq.clear();
        self.flowing = false;
    }

    /// `out` samples at `rate`. The clocks of the radio and of the sound card
    /// differ a little: the stock is kept level by reading faster or slower.
    pub fn read(&mut self, rate: f64, out: &mut [[f64; 2]]) {
        let mut l = self.line.lock().unwrap();
        out.fill([0.0; 2]);
        let stock = STOCK * l.rate;
        if l.iq.len() as f64 > 4.0 * stock {
            let n = l.iq.len() - stock as usize;
            l.iq.drain(..n);
        }
        if !self.flowing && (l.iq.is_empty() || (l.iq.len() as f64) < stock) {
            return;
        }
        self.flowing = true;
        let step = l.rate / rate * (1.0 + (0.01 * (l.iq.len() as f64 / stock - 1.0)).clamp(-0.01, 0.01));
        for o in out {
            if l.iq.len() < 3 {
                self.flowing = false;
                return;
            }
            let (a, b) = (l.iq[0], l.iq[1]);
            for c in 0..2 {
                o[c] = a[c] as f64 * (1.0 - self.pos) + b[c] as f64 * self.pos;
            }
            self.pos += step;
            while self.pos >= 1.0 && l.iq.len() > 1 {
                self.pos -= 1.0;
                l.iq.pop_front();
            }
        }
    }
}

fn wanted(l: &Mutex<Line>, i: usize) -> u32 {
    let w = l.lock().unwrap().want;
    if w.0 == i { w.1 } else { 0 }
}

/// Samples from one skimmer, for as long as something is wanted of it.
fn receive(addr: &str, i: usize, line: &Mutex<Line>) -> std::io::Result<()> {
    let a = addr.to_socket_addrs()?.next().ok_or(std::io::ErrorKind::NotFound)?;
    let mut s = TcpStream::connect_timeout(&a, Duration::from_secs(3))?;
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut asked = 0;
    loop {
        let hz = wanted(line, i);
        if hz == 0 {
            return Ok(());
        }
        if hz != asked {
            asked = hz;
            s.write_all(format!("{hz}\n").as_bytes())?;
        }
        let mut h = [0; 12];
        s.read_exact(&mut h)?;
        let v: Vec<u32> = h.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let (hz, rate, n) = (v[0], v[1], v[2] as usize);
        if !(1000..=1_000_000).contains(&rate) || n > 1 << 20 {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let mut b = vec![0; 8 * n];
        s.read_exact(&mut b)?;
        let mut l = line.lock().unwrap();
        // Those of the frequency before are still under way.
        if l.want == (i, hz) {
            l.rate = rate as f64;
            l.iq.extend(b.chunks_exact(8).map(|c| [f32::from_le_bytes([c[0], c[1], c[2], c[3]]), f32::from_le_bytes([c[4], c[5], c[6], c[7]])]));
            if n == 0 {
                l.status = Some(format!("{addr} does not receive {:.1} kHz", hz as f64 / 1e3));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;

    /// A skimmer that sends the value `v` for every frequency.
    fn skimmer(v: f32) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut line = String::new();
                std::io::BufReader::new(s.try_clone().unwrap()).read_line(&mut line).unwrap();
                let mut b: Vec<u8> = [line.trim().parse().unwrap(), 8000u32, 400].iter().flat_map(|x| x.to_le_bytes()).collect();
                (0..400).for_each(|_| b.extend([v.to_le_bytes(), 0f32.to_le_bytes()].concat()));
                while s.write_all(&b).is_ok() {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
        addr
    }

    #[test]
    fn hears_the_skimmer_it_wants() {
        let mut n = Net::new(vec![skimmer(0.25), skimmer(0.5)]);
        for (i, want) in [(0, 0.25), (1, 0.5), (0, 0.25)] {
            n.tune(Some((i, 7_020e3)));
            let mut b = [[0.0; 2]; 160];
            for _ in 0..200 {
                n.read(8000.0, &mut b);
                if b[159][0] != 0.0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!((b[159][0] - want).abs() < 1e-6, "{i}: {:?}", b[159]);
        }
        n.tune(None);
        let mut b = [[1.0; 2]; 10];
        n.read(8000.0, &mut b);
        assert_eq!(b, [[0.0; 2]; 10]);
    }

    #[test]
    fn says_when_there_is_no_sound() {
        let mut n = Net::new(vec!["127.0.0.1:1".into()]);
        n.tune(Some((0, 7e6)));
        let s = n.status();
        let told = (0..100).find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            s.take()
        });
        assert!(told.unwrap().starts_with("No sound from 127.0.0.1:1"));
    }
}
