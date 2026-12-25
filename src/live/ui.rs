//! The screen of `live`: the stations, the contact being made, the log.

use super::{Session, Typing};
use crate::log::utc_hms;
use crate::qso::{Say, State};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Paragraph, Row, Table, TableState, Wrap};

fn block<'a>(title: &'a str, active: bool) -> Block<'a> {
    let b = Block::bordered().border_type(BorderType::Rounded).title(format!(" {title} "));
    if active { b.border_style(Style::new().fg(Color::Cyan)).title_style(Style::new().bold()) } else { b.border_style(Style::new().fg(Color::DarkGray)) }
}

/// Keys and what they do, for the bottom line.
fn keys(wide: bool, v: &[(&str, &str)]) -> Line<'static> {
    v.iter().flat_map(|(k, what)| {
        let (k, what) = if wide { (format!(" {k} "), format!(" {what}  ")) } else { (k.to_string(), format!(" {what} ")) };
        [Span::from(k).black().on_gray(), Span::from(what)]
    }).collect::<Vec<_>>().into()
}

impl Session<'_> {
    pub fn draw(&self, f: &mut Frame, now: f64) {
        let logged = 5.min(self.log.qsos.len()).max(1) as u16 + 2;
        let [head, main, log, note, help] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(8), Constraint::Length(logged), Constraint::Length(1), Constraint::Length(1)]).areas(f.area());
        f.render_widget(self.head(now), head);
        // Side by side where there is room, else the contact alone.
        let working = self.contact.is_some();
        if main.width >= 100 {
            let [list, contact] = Layout::horizontal([Constraint::Min(56), Constraint::Length(46)]).areas(main);
            self.draw_list(f, list, now);
            self.draw_contact(f, contact, now);
        } else if working {
            self.draw_contact(f, main, now);
        } else {
            self.draw_list(f, main, now);
        }
        self.draw_log(f, log);
        f.render_widget(
            match &self.typing {
                Some(Typing::Exchange(s)) => Line::from(vec![" its exchange: ".into(), format!("{s}_").bold().yellow(), "   Enter, Esc".dark_gray()]),
                Some(Typing::Call(s)) => Line::from(vec![" call: ".into(), format!("{s}_").bold().yellow(), "   Enter, Esc".dark_gray()]),
                None => Line::from(format!(" {}", self.note)).yellow(),
            },
            note,
        );
        f.render_widget(
            if working {
                let more: &[_] = if self.rig.is_some() { &[("t", "tune")] } else { &[] };
                keys(help.width >= 100, &[&[("Enter", if self.transmits() { "SEND/log" } else { "sent/log" }), ("c", "call"), ("r", "rprt"), ("b", "both"), ("n", "nr"), ("a", "nr?"), ("e", "edit"), ("l", "log"), ("x", "leave")], more].concat())
            } else {
                keys(help.width >= 100, &[("1-9", "work"), ("\u{2191}\u{2193} Enter", "work"), ("/", "call"), ("u", "undo"), ("^C", "quit")])
            },
            help,
        );
    }

    fn head(&self, now: f64) -> Line<'static> {
        let time = if now > 0.0 { format!(" {} UTC ", utc_hms(now)) } else { " waiting for the skimmer ".into() };
        let mut v = vec![Span::from(time).black().on_cyan().bold()];
        let k = self.su.contest;
        if let (Some(m), Some(long)) = (k.minutes(now), k.length())
            && m < long
        {
            v.push(match k.part() {
                Some(part) => {
                    let left = ((part - m % part) * 60.0) as u32;
                    format!("  part {}/{:.0}, {}:{:02} left", (m / part) as u32 + 1, (long / part).ceil(), left / 60, left % 60).into()
                }
                None => format!("  {:.0} min left", (long - m).ceil()).into(),
            });
        }
        v.push(format!("  {}  ", self.log.summary()).bold());
        v.push(format!("next {}", self.my_code()).green());
        v.push(format!("  {} stations", self.running).dark_gray());
        if let Some(r) = &self.rig {
            v.push(match r {
                _ if !r.up => "  no radio".red().bold(),
                _ if r.transmit && self.sending(now) => "  SENDING".white().on_red().bold(),
                _ if r.transmit => "  radio: sends".yellow(),
                _ => "  radio: tuned only".dark_gray(),
            });
        }
        for (a, _) in self.links.iter().filter(|l| !l.1) {
            v.push(format!("  no {a}").red().bold());
        }
        v.into()
    }

    fn draw_list(&self, f: &mut Frame, area: Rect, now: f64) {
        let working = self.contact.as_ref().map(|c| c.call.as_str());
        let rows = self.list.iter().enumerate().map(|(i, c)| {
            let s = &c.station;
            let bar = "\u{2588}".repeat((s.snr_db / 10.0).round().clamp(0.0, 5.0) as usize);
            let new = !c.new_mults.is_empty();
            let row = Row::new(vec![
                Span::from((i + 1).to_string()).dark_gray(),
                Span::from(format!("{:.1}", s.freq_hz / 1e3)),
                if new { s.call.clone().green().bold() } else { s.call.clone().into() },
                Span::from(format!("{bar:<5}{:3.0}", s.snr_db)).blue(),
                Span::from(self.copy.expects(&s.call, now).unwrap_or("?".into())),
                Span::from(format!("{:.0}%", 100.0 * c.chance)),
                Span::from(format!("{:.0}", c.rate)),
                // In TTC the station itself is the multiplier.
                Span::from(if c.new_mults == [s.call.as_str()] { "new".into() } else { c.new_mults.join(", ") }).green(),
            ]);
            match working {
                Some(w) if w == s.call => row.reversed(),
                Some(_) => row.dim(),
                None if i == self.selected() => row.reversed(),
                None => row,
            }
        });
        let dupes = self.dupes.iter().enumerate().map(|(i, s)| {
            let row = Row::new(["".into(), format!("{:.1}", s.freq_hz / 1e3), s.call.clone(), format!("     {:3.0}", s.snr_db), "".into(), "".into(), "".into(), "DUPE".into()]).dark_gray();
            if working.is_none() && self.list.len() + i == self.selected() { row.reversed() } else { row }
        });
        let rows = rows.chain(dupes);
        // Scrolls to the marked one if they do not all fit.
        let mut state = TableState::new().with_selected(self.selected());
        let w = [1, 7, 9, 8, 5, 4, 4].map(Constraint::Length).into_iter().chain([Constraint::Min(8)]);
        let head = Row::new(["", "kHz", "call", "signal", "exch", "", "/min", "new"]).dark_gray();
        let mut frame = block("Stations", working.is_none());
        if let Some(w) = self.su.contest.warning() {
            frame = frame.title_bottom(Line::from(format!(" {w} ")).red().bold());
        }
        f.render_stateful_widget(Table::new(rows, w).header(head).block(frame), area, &mut state);
    }

    fn draw_contact(&self, f: &mut Frame, area: Rect, now: f64) {
        let Some((a, q, ready)) = self.advice(now) else {
            f.render_widget(Paragraph::new("\n pick a station".dark_gray()).block(block("Contact", false)), area);
            return;
        };
        let c = self.contact.as_ref().expect("advice needs one");
        let title = format!("{}  {:.2} kHz", c.call, c.freq_hz / 1e3);
        let (what, style) = match a.say {
            _ if !ready => ("...".to_string(), Style::new().fg(Color::DarkGray)),
            _ if q.state == State::Done => ("Enter to log".into(), Style::new().fg(Color::White).bg(Color::Blue)),
            Say::Nothing => ("wait".into(), Style::new().fg(Color::Gray)),
            say if a.sure => (format!("SEND  {}", self.text(say)), Style::new().fg(Color::Black).bg(Color::Green)),
            say => (format!("SEND?  {}", self.text(say)), Style::new().fg(Color::Black).bg(Color::Yellow)),
        };
        let exchange = match (q.exchange(), q.certainty()) {
            (Some(x), Some(p)) => vec![x.to_string().bold(), Span::from(format!("  {:.0}%", 100.0 * p)).fg(if q.doubtful { Color::Yellow } else { Color::Green })],
            (Some(x), None) => vec![x.to_string().bold()],
            (None, _) => vec!["?".into(), format!("  expected {}", self.copy.expects(&c.call, now).unwrap_or("?".into())).dark_gray()],
        };
        let from = c.words.len().saturating_sub(12);
        let mut heard = vec![Span::from(" heard     ").dark_gray()];
        for w in &c.words[from..] {
            let w = format!("{w} ");
            heard.push(if w.contains(&self.su.mycall) { w.cyan().bold() } else { w.into() });
        }
        let text = Text::from(vec![
            Line::default(),
            Line::from(vec![" ".into(), Span::styled(format!("  {what}  "), style.bold())]),
            Line::from(format!("   {}", if ready { a.why } else { "still sending" })).dark_gray(),
            Line::default(),
            Line::from([vec![Span::from(" exchange  ").dark_gray()], exchange].concat()),
            Line::from(heard),
        ]);
        f.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }).block(block(&title, true)), area);
    }

    fn draw_log(&self, f: &mut Frame, area: Rect) {
        let all = &self.log.qsos;
        let rows = all.iter().rev().take(5).map(|q| {
            Row::new([utc_hms(q.t), format!("{:.1}", q.freq_hz / 1e3), q.call.clone(), q.sent.clone(), q.rcvd.clone()])
        });
        let title = format!("Log: {}", all.len());
        let w = [8, 8, 12, 6, 6].map(Constraint::Length);
        f.render_widget(Table::new(rows, w).block(block(&title, false)), area);
    }
}
