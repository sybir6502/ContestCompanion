//! ContestCompanion: listens to a skimmer during a CW contest and tells the
//! operator which station to call next. It transmits only with --transmit, one
//! key press of the operator at a time.

mod calls;
mod copy;
mod cty;
mod drill;
mod feed;
mod live;
mod log;
mod net;
mod practice;
mod qso;
mod rank;
mod report;
mod rig;
mod rules;
mod serial;
mod sim;
mod sound;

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
    /// List the contests, or show the rules of one as a file to begin another with
    Contests { name: Option<String> },
    /// Listen to a running skimmer and show whom to call
    Live {
        /// Where the skimmer serves its words (skimmer decode --words-port 7373 --audio-port 7374: the sound is on the next port). Several, e.g. one per band: say it again for each
        #[arg(long, default_value = "127.0.0.1:7373")]
        skimmer: Vec<String>,
        /// Practice: words of a recording ("skimmer words") instead of the skimmer, at normal speed
        #[arg(long, value_name = "PATH")]
        replay: Option<PathBuf>,
        /// Start this many minutes into the recording
        #[arg(long, default_value_t = 5.0, requires = "replay")]
        skip: f64,
        /// The recording itself, to hear its stations, with its .meta (default: iq.cs16 next to the words)
        #[arg(long, value_name = "PATH", requires = "replay")]
        iq: Option<PathBuf>,
        /// Without sound
        #[arg(long)]
        mute: bool,
        /// Log to continue or begin (default: ~/.local/share/contest-companion, going on with one of the last two days)
        #[arg(long, value_name = "PATH")]
        log: Option<PathBuf>,
        /// What we send after the report, where it is neither a number nor our zone
        #[arg(long)]
        exchange: Option<String>,
        /// Our speed: how long the program takes what it hears for our own signal
        #[arg(long, default_value_t = 28.0)]
        wpm: f64,
        /// Serial port of the radio (FTX-1: its CAT-1): picking a station tunes it. Or HOST:PORT of a skimmer's --tx-port: its Hermes Lite 2 sends
        #[arg(long, value_name = "PORT", conflicts_with = "replay")]
        rig: Option<String>,
        /// Which radio is on the serial port
        #[arg(long, value_enum, default_value = "ftx1", requires = "rig")]
        radio: rig::Kind,
        /// Speed of the port as set in the radio (default: FTX-1 38400, IC-7300 19200)
        #[arg(long, requires = "rig")]
        rig_baud: Option<u32>,
        /// Added to the skimmer's frequencies when tuning [Hz]
        #[arg(long, default_value_t = 0.0, requires = "rig", allow_hyphen_values = true)]
        rig_offset: f64,
        /// Let the radio send what a key press stands for. On the FTX-1 it overwrites CW memory 5, and with BK-IN off only the sidetone is heard
        #[arg(long, requires = "rig")]
        transmit: bool,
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
    /// Take part in a recorded contest: whom would each way of choosing have worked
    Simulate(SimArgs),
    /// Contacts with a made-up station that asks back: does the program answer it right
    Drill {
        /// Contacts per quality of reception
        #[arg(long, default_value_t = 20000)]
        contacts: u32,
        /// Use random calls from the database instead of ours
        #[arg(long)]
        any_call: bool,
        /// Try real answers of stations from this file ("MYCALL HISCALL words..." per line)
        #[arg(long, value_name = "PATH")]
        replay: Option<PathBuf>,
        /// Take serial numbers as they are read, without a forecast (for comparison)
        #[arg(long)]
        plain: bool,
        /// Show this many of the wrong answers
        #[arg(long, default_value_t = 0)]
        show: usize,
        #[command(flatten)]
        common: Common,
    },
}

#[derive(Args)]
struct SimArgs {
    /// Words of the whole recording ("skimmer words")
    file: PathBuf,
    /// RBN log of the same time and band (skimmer's tools/rbn_log.py): only stations in it are real
    #[arg(long)]
    rbn: PathBuf,
    /// Calls in a row to the same station before giving up
    #[arg(long, default_value_t = 3)]
    tries: u32,
    /// Seconds before a station that did not answer is called again
    #[arg(long, default_value_t = 300.0)]
    pause: f64,
    /// Seconds of silence on the frequency before giving up
    #[arg(long, default_value_t = 10.0)]
    quiet: f64,
    /// Seconds to wait for a station to call before giving up
    #[arg(long, default_value_t = 45.0)]
    wait: f64,
    /// Runs per way of choosing, each with other luck
    #[arg(long, default_value_t = 20)]
    runs: u64,
    /// Write the contacts of the first run of the ranking
    #[arg(long)]
    log: bool,
    /// Write every station believed to run, and whether it did, to this file
    #[arg(long, value_name = "PATH")]
    stations: Option<PathBuf>,
    #[command(flatten)]
    common: Common,
}

#[derive(Args)]
struct Common {
    /// Name of the contest (`contest-companion contests` lists them), or a file with its rules
    #[arg(long, value_name = "NAME")]
    contest: String,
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
        let cty = cty::Cty::load(&cty)?;
        let mycall = self.mycall.to_uppercase();
        Ok(report::Setup {
            contest: rules::Contest::load(&self.contest, &cty)?,
            me: cty.lookup(&mycall).with_context(|| format!("{mycall}: country unknown"))?.clone(),
            cty,
            mycall,
            goal_points: self.goal_points,
            goal_mults: self.goal_mults,
            every: self.every,
        })
    }
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Contests { name } => {
            print!("{}", name.map_or_else(|| Ok(rules::list()), |n| rules::text(&n))?);
            Ok(())
        }
        Cmd::Live { skimmer, replay, skip, iq, mute, log, exchange, wpm, rig, radio: kind, rig_baud, rig_offset, transmit, common } => {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs_f64();
            let su = common.setup()?;
            let path = log.map_or_else(|| live::log_path(su.contest, replay.is_some(), now), Ok)?;
            let iq = iq.or_else(|| Some(replay.as_ref()?.with_file_name("iq.cs16")).filter(|p| p.exists()));
            let silent = replay.is_some() && !mute && iq.is_none();
            let practice = if replay.is_some() {
                let sound = if mute { None } else { Some(sound::play(iq.map_or(sound::Band::None, sound::Band::File))?) };
                Some(practice::Practice::new(now as u64, su.contest.all_numbers(), sound))
            } else {
                None
            };
            // On the air the program is of use without sound too.
            let mut radio = None;
            if practice.is_none() && !mute && std::io::IsTerminal::is_terminal(&std::io::stdout()) {
                let at = skimmer
                    .iter()
                    .map(|s| {
                        let (host, port) = s.rsplit_once(':').with_context(|| format!("{s}: HOST:PORT"))?;
                        Ok(format!("{host}:{}", port.parse::<u16>().ok().and_then(|p| p.checked_add(1)).with_context(|| format!("{s}: HOST:PORT"))?))
                    })
                    .collect::<Result<_>>()?;
                radio = sound::play(sound::Band::Net(at)).inspect_err(|e| eprintln!("{e:#}")).ok();
            }
            let from = replay.map_or(live::Source::Skimmers(skimmer), |p| live::Source::File(p, skip.max(0.0)));
            let mut session = live::Session::new(&su, path, exchange, wpm.clamp(5.0, 60.0))?;
            if silent {
                session.note = "No recording of the band (--iq): stations are heard only once you call them".into();
            }
            let rig = rig.map(|path| {
                let k = su.contest;
                let plan = rig::Plan { offset: rig_offset, transmit, wpm: session.speed_for_radio(transmit), allows: Box::new(move |hz| k.allows(hz)) };
                (path, kind, rig_baud, plan)
            });
            live::run(from, session, practice, radio, rig)
        }
        Cmd::Report { file, readings, hours, common } => {
            let mut out = std::io::BufWriter::new(std::io::stdout().lock());
            report::report(feed::file(&file)?, &common.setup()?, readings, hours, &mut out)?;
            Ok(out.flush()?)
        }
        Cmd::Drill { replay: Some(f), show, common, .. } => drill::replay(&common.setup()?, &f, show, &mut std::io::stdout().lock()),
        Cmd::Drill { contacts, any_call, plain, show, common, .. } => drill::drill(&common.setup()?, contacts, any_call, plain, show, &mut std::io::stdout().lock()),
        Cmd::Simulate(a) => {
            let p = sim::Plan { tries: a.tries, pause: a.pause, quiet: a.quiet, wait: a.wait, runs: a.runs, log: a.log, stations: a.stations };
            sim::simulate(feed::file(&a.file)?, &a.rbn, &a.common.setup()?, &p, &mut std::io::stdout().lock())
        }
    }
}
