# Contest files

One file per contest. Those here are built into the program. Your own go to
`~/.config/contest-companion/contests/`: `club.toml` there is `--contest club`, and
one with the name of a built-in contest replaces it. `--contest path/to/club.toml`
works too.

The easiest way is to begin with a contest that is similar:

```sh
mkdir -p ~/.config/contest-companion/contests
contest-companion contests                 # what there is, and what is wrong with it
contest-companion contests xmas > ~/.config/contest-companion/contests/club.toml
```

A mistake in the file stops the program at the start and is shown with its place.
What the program cannot know is whether the file says the same as the rules of the
contest: work out the points of a few contacts by hand and compare.

## General

| | |
|---|---|
| `name` | shown in the list |
| `cabrillo` | the contest in a Cabrillo log |
| `multipliers_per_band` | `true`: they count again on every band |
| `start`, `minutes` | of contests of a few hours: UTC (`"08:30"`) and length. Leave both out for a weekend |
| `part` | a station can be worked again after this many minutes (TTC: 15) |
| `segments` | where contacts count, in kHz: `[[3510, 3560], [7010, 7040]]`. Without it: all contest bands |
| `send` | `"serial"`: we send a number, where `[[exchange]]` does not tell it |
| `multiplier_weight` | how many times a multiplier counts, by band: `{ "80m" = 4, "40m" = 3 }` |
| `warning` | shown all the time, for what the operator must not forget |
| `moves_on` | `true`: who called CQ has to leave the frequency after the contact |

Put these before the first `[[...]]`.

## `[[exchange]]`: what a station sends after the report

The first one that fits a station counts. `receive` is one of:

* `"serial"`: a number, another one in every contact
* `"cq zone"`, `"itu zone"`
* `"dok"`: a DOK or `NM`
* `"year"`: two digits, the year of the first licence
* `"itu zone or society"`: IARU HF. `[societies]` has the societies by country,
  `officials` in `[lists]` what else may be sent
* the name of a list of yours, for states, counties and the like:

  ```toml
  [lists]
  county = ["BJ", "BM", "CK"]
  ```
* `"nothing"`: contacts with it do not count

The same table tells what we send ourselves: a number or our zone. If it is anything
else, the program asks for `--exchange`.

## `[[points]]`: what a contact is worth

Again the first that fits. The last one has no `when`: it is for all the rest.

`[[bonus]]` adds points at certain hours: `start = "Sat 23:00"`, `end = "Sun 05:00"`,
`points = 2`.

## `[[multipliers]]`

All that fit count. `count` is `"cq zone"`, `"itu zone"`, `"country"` (DXCC and WAE),
`"dxcc country"`, `"prefix"` (as in WPX), `"call area"` (country and digit: `SM3`, `K1`), `"call"`, `"exchange"` or `"society"`.
`label` is put in front of it on the screen, `except` lists what is none
(`["NM"]`).

## `when`

All that is given has to be true.

| | |
|---|---|
| `country = ["9A"]`, `not_country` | main prefix of the country in `cty.dat` (Germany is `DL`, Cuba `CM`) |
| `continent = ["EU"]` | of the station |
| `our_continent = "NA"` | ours |
| `own_country`, `own_continent` | `true`: the same as ours, `false`: another |
| `own_itu_zone` | the same; not in `[[exchange]]` |
| `headquarters` | a headquarters station or an official; not in `[[exchange]]` |
| `bands = ["80m", "40m"]` | in `[[points]]` only |

## What does not fit

Whatever needs more than this has to be written in the program (`src/rules.rs`), as
the QTC traffic of the WAE contest would be.
