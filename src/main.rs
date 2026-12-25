//! ContestCompanion: listens to a skimmer during a CW contest and tells the
//! operator which station to call next. It does not transmit.

mod calls;
mod copy;
mod cty;
mod feed;
mod log;
mod rank;
mod report;
mod rules;

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use std::io::Write;
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Listen to a running skimmer and show whom to call
    Live {
        /// Where the skimmer serves its words (skimmer decode --words-port)
        #[arg(long, default_value = "127.0.0.1:7373")]
        skimmer: String,
        #[command(flatten)]
        common: Common,
    },
    /// Go through a recorded contest (a file written by "skimmer words")
    Report {
        file: PathBuf,
        /// Write every exchange read and every station coming and going
        #[arg(long)]
        readings: bool,
        /// Length of the contest the recording stands for [h]
        #[arg(long, default_value_t = 0.25)]
        hours: f64,
        #[command(flatten)]
        common: Common,
    },
}

#[derive(Args)]
struct Common {
    #[arg(long, value_enum)]
    contest: rules::Contest,
    /// Our callsign
    #[arg(long)]
    mycall: String,
    /// Country file (cty.dat from country-files.com)
    #[arg(long, value_name = "PATH")]
    cty: Option<PathBuf>,
    /// Callsign database (MASTER.SCP from supercheckpartial.com)
    #[arg(long, value_name = "PATH")]
    scp: Option<PathBuf>,
    /// Expected QSO points in the whole contest
    #[arg(long, default_value_t = 1000.0)]
    goal_points: f64,
    /// Expected multipliers in the whole contest
    #[arg(long, default_value_t = 150.0)]
    goal_mults: f64,
    /// Show the stations to call this often [s] (0 = never)
    #[arg(long, default_value_t = 10.0)]
    every: f64,
}

impl Common {
    /// Files not named are looked for in ~/.config/contest-companion, then
    /// in the skimmer's configuration.
    fn setup(self) -> Result<report::Setup> {
        let find = |given: Option<PathBuf>, name: &str| {
            given.or_else(|| {
                let c = PathBuf::from(std::env::var_os("HOME")?).join(".config");
                ["contest-companion", "skimmer"].iter().map(|d| c.join(d).join(name)).find(|p| p.exists())
            })
        };
        let cty = find(self.cty, "cty.dat").context("no country file: --cty cty.dat (from country-files.com)")?;
        match find(self.scp, "MASTER.SCP") {
            Some(p) => eprintln!("{}: {} calls", p.display(), calls::load_scp(&p).with_context(|| p.display().to_string())?),
            None => eprintln!("No MASTER.SCP: calls are not checked, expect more false ones"),
        }
        Ok(report::Setup {
            contest: self.contest,
            cty: cty::Cty::load(&cty)?,
            mycall: self.mycall.to_uppercase(),
            goal_points: self.goal_points,
            goal_mults: self.goal_mults,
            every: self.every,
        })
    }
}

fn live(addr: &str, su: &report::Setup) -> Result<()> {
    let me = su.cty.lookup(&su.mycall).with_context(|| format!("{}: country unknown", su.mycall))?.clone();
    let mut copy = copy::Copy::new(su.contest, me.clone(), &su.cty);
    // Contacts cannot be entered yet: every station is taken as not worked.
    let log = log::Log::new(su.contest, me);
    let o = rank::Outlook { goal_points: su.goal_points, goal_mults: su.goal_mults, done: 0.0 };
    let mut next = 0.0;
    loop {
        match feed::connect(addr) {
            Ok(events) => {
                eprintln!("{addr}: connected");
                for e in events {
                    let Ok(e) = e else { break };
                    copy.tick(e.t());
                    if let feed::Event::Word(w) = &e {
                        copy.feed(w);
                    }
                    if su.every > 0.0 && e.t() >= next {
                        next = e.t() + su.every;
                        let st = copy.stations(e.t());
                        let mut out = std::io::stdout().lock();
                        writeln!(out, "--- {} UTC, {} stations running", log::utc_hms(e.t()), st.len())?;
                        report::table(&rank::rank(&st, &log, &su.cty, &o, e.t()), &mut out)?;
                    }
                }
                eprintln!("{addr}: connection lost, trying again");
            }
            Err(e) => eprintln!("{e:#}, trying again"),
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Live { skimmer, common } => live(&skimmer, &common.setup()?),
        Cmd::Report { file, readings, hours, common } => {
            let mut out = std::io::BufWriter::new(std::io::stdout().lock());
            report::report(feed::file(&file)?, &common.setup()?, readings, hours, &mut out)?;
            Ok(out.flush()?)
        }
    }
}
