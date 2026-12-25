# ContestCompanion

Listens to a CW contest through a skimmer and tells the operator whom to call
next. The operator decides and starts every contact; the program does not
transmit. Early work, not used in a real contest yet. Progress and plans (in Polish): `STATUS.md`.

It knows CQ WW, ARRL DX (from outside W/VE), SP DX (from Poland), 9A DX and
Tuesday's Telegraphy Contest (TTC), as seen from Europe.

## How it chooses

Stations are sorted by expected gain per minute: QSO points, the value of new
multipliers, signal strength, how long ago the station was heard, how many
others call it. The exchange a station sends in its other contacts is read
too, so it is often known before the call.

## Use

It needs the skimmer from <https://github.com/sybir6502/skimmer> with
`--words-port`, the country file `cty.dat` (<https://www.country-files.com/>)
and preferably `MASTER.SCP` (<https://www.supercheckpartial.com/>), both in
`~/.config/contest-companion/`.

```sh
cargo build --release

# live, the skimmer on this computer or another one
skimmer decode --freq 7028 --decoder bayes --words-port 7373 --audio-port 7374
contest-companion live --contest ttc --mycall SP5XYZ --skimmer 127.0.0.1:7373

# from a recording of the band
skimmer words iq.cs16 > words.jsonl
contest-companion report words.jsonl --contest ninea --mycall SP5XYZ
```

`contest-companion simulate` takes part in a recorded contest on paper and
compares the ranking with calling the loudest station first and with going up
the band. It needs the RBN log of the same hours. Whether a station would have
heard us is assumed, everything else comes from the recording.

`contest-companion drill` tries the replies to `AGN`, `NR?`, `SQ5?` and the like
on a made-up station, read through a decoder that errs as often as the real one.

Serial numbers are checked against those the station sent before: after 046 comes
047 or a little more. A number that is not certain is asked for again. The list of
stations shows the number to expect as `~47`.

### Working a contest with it

On a terminal `live` shows the stations worth calling. `1` to `9`, or the arrows and Enter,
picks one; then
the program follows what it answers and shows what to send next. Send it with your
own key and press Enter as you start: that is how the program knows what has been
sent. If you send something else, say so with `c` (call), `r` (report), `b` (both),
`n` (number) or `a` (`NR?`). When the station has confirmed, Enter logs the contact;
`l` logs it at any time, `e` types the exchange, `x` leaves the station, `u` takes
back the last log entry. Set `--wpm` to your speed: while you send, what the skimmer
hears is taken for your own signal.

Stations in the log already stay at the end of the list, in grey and marked `DUPE`.

The log is saved after every contact (`~/.local/share/contest-companion/`, or
`--log`), with a Cabrillo file next to it. Look through its header before sending it
in. SP DX needs `--exchange` with your province, ARRL DX with your power.

The highlighted station is heard through the skimmer's receiver, if the skimmer runs
with `--audio-port` (the port after that of the words) and there is `aplay`; `--mute`
does without. Any number of operators can use one skimmer, each listening to another
station. `--skimmer` can be given several times, for instance one receiver per band:
their stations come in one list, and each is heard through the receiver that hears it.

To practise, play a recording of the band at normal speed, here from its 30th minute:

```sh
contest-companion live --contest ttc --mycall SP5XYZ --replay words.jsonl --iq iq.cs16 --skip 30
```

You hear the station that is highlighted, or picked, as it is on the recording (`--iq`, by default
`iq.cs16` next to the words; its `.meta` file has to be there too). Once you press Enter to call it, it is replaced by a made-up one
that answers you, asks back, errs and sometimes works somebody else first. Your own
keying is heard too, at a lower pitch, and the program copies the answers with the
delay and the errors of the real decoder. With `--contest ttc` the zones of the
recording become serial numbers, but only on the screen. The log is a separate one.
`--mute` is without sound; sound needs `aplay`.

When the output is not a terminal, `live` only prints the list now and then.

Most contests put anybody who uses a skimmer in the assisted (unlimited)
category, and CQ WW and 9A DX require that a human starts every change of
frequency, every call and every log entry.

`tools/contacts.py` follows the contacts of a recorded contest step by step
and counts how many the program would have managed.

License: MIT.
