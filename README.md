# ContestCompanion

Listens to a CW contest through a skimmer and tells the operator whom to call
next. The operator decides and starts every contact. It can tune a Yaesu FTX-1 or an Icom IC-7300 and have
it send, one key press at a time ([below](#with-a-radio-yaesu-ftx-1)), or the Hermes Lite 2 of the skimmer. It is also a
contest simulator: practise on a recording of a real band ([below](#contest-simulator-practise-on-a-recorded-band)). Early work, not used in a real contest yet. Progress and plans (in Polish): `STATUS.md`.

Contests it knows, as seen from Europe:

| `--contest` | contest | received after the report |
|---|---|---|
| `cqww` | CQ WW DX CW | CQ zone |
| `wpx` | CQ WPX CW | number |
| `iaru` | IARU HF Championship | ITU zone, or the society of a headquarters station (`PZK`) |
| `arrldx` | ARRL DX CW, from outside W/VE | state or province |
| `spdx` | SP DX, from Poland | number |
| `ninea` | 9A DX | ITU zone, from Croatia the county |
| `xmas` | DARC Christmas contest, 26 December | from Germany the DOK or `NM`, else a number |
| `ttc` | Tuesday's Telegraphy Contest | number |
| `sac` | Scandinavian Activity Contest CW, from outside Scandinavia | number |
| `lzdx` | LZ DX | ITU zone, from Bulgaria the district |
| `okom` | OK/OM DX CW | from OK and OM the county, else a number |
| `rdxc` | Russian DX | from Russia the oblast, else a number |
| `hadx` | Hungarian DX, **for practice only** | from Hungary the county, else a number |
| `euhfc` | European HF Championship | year of the first licence (`82`) |
| `wae` | WAE DX CW, from Europe, **without QTCs** | number |

The rules are in files, `contests/*.toml`, so a contest can be added or changed without
programming: see [`contests/README.md`](contests/README.md).
`contest-companion contests` lists all there are.

The rules of the Hungarian DX contest allow the DX cluster but "any other human or
automated assistance (eg. special software, AI etc.) is prohibited", so do not use the
program on the air there. In WAE it knows contacts only; QTCs, a large part of the
points, have to be logged elsewhere, and its log is not complete.

Where we send neither a number nor our zone, say what: `--exchange`. Special DOKs
(`25SCPO`) are not recognized by the program; type them in with `e`.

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

When the output is not a terminal, `live` only prints the list now and then.

### With a radio: Yaesu FTX-1

**Not tried on a radio yet.** The commands come from Hamlib's driver and the radio's
manual, so begin as described here, without a signal on the air.

```sh
contest-companion live --contest ttc --mycall SP5XYZ --rig /dev/ttyUSB0             # tunes only
contest-companion live --contest ttc --mycall SP5XYZ --rig /dev/ttyUSB0 --transmit  # and sends
```

`--rig` is the port of the radio's CAT-1 (on Linux your user has to be in the group `dialout`). Picking a station puts the radio on its
frequency, in CW; `t` does so again. If the radio is beside the stations by the same
amount every time, correct that with `--rig-offset` (Hz).

With `--transmit` the keys that otherwise say "sent" make the radio send: Enter what
is shown, `c`, `r`, `b`, `n`, `a` the rest. One key press is one transmission; a key held down
does not repeat it. **Esc stops a transmission at once**, and so does the end of the
program. The text is written to CW memory 5 of the radio, **whatever was in it is lost**,
and played from there at the speed of `--wpm`. Paddle and key go on working.

In the radio, once:

* CAT-1 RATE 38400 (or say `--rig-baud`).
* CW SETTING → KEYER → CW MEMORY 5: `TEXT`.
* CW SETTING → PC KEYING and every RPTT SELECT: `OFF`, or opening the port may key the
  transmitter.
* TX TIME OUT TIMER: 1 min. This also ends what no program can end any more.
* The power. The program never changes it.

First try it with BK-IN **off**: the radio then plays the text in the sidetone and
transmits nothing. Next with BK-IN on, lowest power and a dummy load, Esc included. Only then with an
antenna, after checking its SWR on the band. The program never switches BK-IN on.

It refuses to send outside the bands of the contest, on the beacon frequencies, when the radio
is not in CW, has been turned away from the station or sends with its other receiver, and
when memory 5 does not hold what is to be sent. A transmission that goes on 4 s longer than
it should is stopped.

### With an Icom IC-7300

**Not tried on a radio yet either**; the commands are from the CI-V table of its manual.

```sh
contest-companion live --contest ttc --mycall SP5XYZ --radio ic7300 --rig /dev/ttyUSB0 [--transmit]
```

The keys and the refusals are the same as for the FTX-1. The radio takes the text directly, so its
memories stay as they are. While it sends, the program watches its SWR meter and stops the
transmission above 3; afterwards it shows the SWR. Speeds: 6 to 48 WPM.

In the radio, under MENU → SET: *Connectors* → *USB SEND*, *USB Keying (CW)* and *USB Keying
(RTTY)* `OFF`; *CI-V Address* `94h`; *CI-V Baud Rate* `Auto`, or say it with `--rig-baud`;
*Function* → *Time-Out Timer (CI-V)* `3min`.

Try it in the same order. With BK-IN **off** the radio does not transmit the text; whether
it is then heard in the sidetone, the manual does not say.

### With the Hermes Lite 2 the skimmer receives with

**Not tried on the air yet.** The skimmer has to run with `--tx-port` (see its README), and
that port is given as `--rig`:

```sh
contest-companion live --contest ttc --mycall SP5XYZ --rig 127.0.0.1:7375 --transmit
```

The keys are the same as above. There is nothing to tune: it sends on the frequency the station was
heard on. Your keying is heard in the loudspeaker, and after each
transmission the bottom line shows power and SWR. As long as the skimmer runs without
`--tx-drive`, it is a rehearsal and nothing is transmitted. The skimmer opens the port to
its own computer only; from another one use `ssh -L 7375:127.0.0.1:7375 user@computer`.

## Contest simulator: practise on a recorded band

Without a radio or a licence, at any time: the program plays a recording of a real
contest at normal speed, and you work the stations in it. All it takes is a
recording made with the skimmer, the files named under [Use](#use), a terminal and
loudspeakers.

```sh
# 1. record a band during a contest (with the .meta file: keep both)
skimmer decode --freq 7028 --decoder bayes --record iq.cs16

# 2. once per recording: write down what was sent in it
skimmer words iq.cs16 > words.jsonl

# 3. take part, here from the 30th minute
contest-companion live --contest ttc --mycall SP5XYZ --replay words.jsonl --iq iq.cs16 --skip 30
```

What happens then:

* The list shows the stations calling at that moment of the recording. The one that is
  highlighted is heard as it is on the band, with its noise, fading and neighbours.
* Pick one and press Enter to call it. From here on a made-up station takes its place:
  it answers you, asks back (`AGN`, `NR?`, a part of your call), errs and sometimes works
  somebody else first. It sends at 25 to 32 words per minute.
* Your own keying is heard too, at a lower pitch. The program copies the answers with
  the delay and the errors of the real decoder, so its hints can be wrong, as in a contest.
* The keys are those of [the section above](#working-a-contest-with-it). Every practice
  run has a log of its own, apart from the real ones.

Use the contest that was recorded. A recording of a contest with zones (CQ WW, 9A DX)
also does for `--contest ttc` and `wpx`: the zones then become serial numbers, but only on the
screen. `--iq` may be left out
when the recording is called `iq.cs16` and lies next to the words. Sound needs `aplay`
(Linux, package `alsa-utils`); `--mute` does without. Nothing is transmitted.

## Rules

Most contests put anybody who uses a skimmer in the assisted (unlimited)
category, and CQ WW and 9A DX require that a human starts every change of
frequency, every call and every log entry. In the DARC Christmas contest a station
that called CQ has to leave the frequency after the contact, so the program drops it
from the list then; no more than 20 changes of band are allowed there, which it does not count.

`tools/contacts.py` follows the contacts of a recorded contest step by step
and counts how many the program would have managed.

License: MIT.
