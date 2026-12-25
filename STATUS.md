# Stan prac i zadania

Przed rozpoczęciem pracy przeczytaj ten plik, a po zakończeniu zaktualizuj.

Ostatnia aktualizacja: 2026-12-25

## Cel i zasady

Program podpowiada, kogo zawołać, żeby wynik był jak najwyższy, a operator
wybiera i zaczyna każdą łączność. CQ WW 2026 (IX.12) i 9A DX wprost zakazują
robotów: człowiek sam zmienia częstotliwość, woła i loguje. ARRL wymaga, żeby
łączność zaczynali bezpośrednio obaj operatorzy. Regulamin TTC o automatach nie
mówi. **Program nic nie nadaje.**

Kod powstał w repozytorium skimmera (gałąź `contest`), wydzielony 2026-12-25.
Po podziale te same nagrania dają te same liczby.

## Wyniki

Pomiar: 2 × 15 min nagrania 9A DX 2026-12-19 (40 m, od 14:06 i 15:21 UTC),
wzorzec: strefa ITU z `cty.dat`, bez krajów o kilku strefach. Reguły powstały
przy oglądaniu błędów z obu fragmentów, więc wynik trzeba potwierdzić na nowych.

| | fragment 1 | fragment 2 |
|---|---|---|
| odczyty stacji prowadzących, pierwsza wersja | 84/105 (80%) | 92/122 (75%) |
| po poprawkach (bez krajów o kilku strefach) | 171/197 (87%) | 250/276 (91%) |
| stacje z powtórzonym odczytem | 17/19 (89%) | 30/31 (97%) |
| wymiana znana przed zawołaniem | 51 z 65 stacji | 63 z 92 |

* Pewność z dekodera Bayesa nie odsiewa błędnych odczytów (szum z samych
  kropek dostaje wysoką); pomaga pomijanie kanałów z szumem i powtórzenia.
* Odczyty stacji odpowiadających są gorsze (72% i 59%).
* Próba na sucho z czasami zmierzonymi na nagraniu (łączność 23 s, czekanie na
  koniec poprzedniej; szansa dowołania się nadal założona), 15 min: ranking 2242
  i 2723 pkt, najgłośniejsze najpierw 1059 i 1158, po kolei 1101 i 682.

**Łączności ludzi krok po kroku** (`tools/contacts.py`, 84 min tego
samego nagrania, których nie oglądano przy pisaniu reguł; kto gdzie był: RBN).
3360 łączności, które dekoder usłyszał:

| czy program by sobie poradził | |
|---|---|
| odpowiedź i wymiana odczytane za pierwszym razem | 41% |
| wymiana odczytana, znak w odpowiedzi zniekształcony | 8% |
| wymiana przegapiona, ale znana z wcześniejszych łączności tej stacji | 15% |
| wymiana przegapiona, trzeba prosić o powtórkę | 8% |
| błędna wymiana (80 ze 108 sprzecznych z wcześniejszymi odczytami) | 3% |
| program nie wiedział, że ta stacja tu jest | 24% |

* Pojedyncze odczyty na tych częściach: 1360/1551 (88%), stacje z powtórzonym
  odczytem 101/110 (92%).
* Prowadzący pytają o niepełny znak często bez `?`: `DK0`, `DK0`, `DK0HB 5NN DU`.
* Dekoder oddaje słowo z medianą 1,5 s po jego końcu: za wolno na odpowiedź.


## Symulacja całych zawodów (`simulate`)

SQ5TK „startuje” w nagraniu 9A DX z 2026-12-19 (14:01–16:00 UTC, tylko 40 m).
Program wybiera z tego, co słyszał do tej chwili, a gdy nadaje, nie słyszy.
Kiedy stacja słucha, komu odpowiada i co z niej odczytano: z nagrania.
**Założone** jest to, czy nas usłyszy, dlatego są cztery warianty. Błędna
wymiana albo zły znak: łączność się nie liczy. Średnie z 40 losowań:

| słyszą nas | ranking | najgłośniejsze | po kolei | łączności/h (r., n., k.) |
|---|---|---|---|---|
| słabo (30%) | 12510 | 10512 | 7454 | 36, 48, 37 |
| średnio (60%) | 15641 | 11920 | 10478 | 45, 52, 45 |
| dobrze (85%) | 18137 | 12377 | 12862 | 53, 54, 51 |
| średnio, bez związku z siłą u nas | 12608 | 7417 | 8673 | 36, 37, 40 |

* **Poprawione dekodowanie** (skimmer od 69f676e nie rozcina słów słabszych stacji)
  dało rankingowi 7–17%; pozostałym sposobom nic. Na starych odczytach ranking miał
  10728, 14006, 16147 i 11808. Rozpoznanych stacji 314 zamiast 271,
  dobrych odczytów wymiany 2003/2313 zamiast 1847/2102.
* **Nie da się dobrze przewidzieć, kiedy stacja będzie słuchać:** etap łączności
  (kto właśnie nadaje) prawie nic nie mówi, mediana czekania to 12–17 s w każdym.
  Czas od ostatniej aktywności mówi, czy stacja jeszcze jest, ale prawie tyle samo
  co czas od jej znaku. Dopasowana formuła zaufania (siła, aktywność, baza)
  poprawia przewidywanie znikomo, więc `there()` zostało bez zmian.
* Operator odchodzi po 10 s ciszy, a najdalej po 45 s.
* **Źle odczytane znaki wyglądają jak rzadkie kraje** (`TI1E`, `C5CQCA`, `N7CW`)
  i ranking wybierał je pierwsze. Znak odczytany raz jest prawdziwy w 45%,
  od trzeciego razu w ok. 80%, spoza MASTER.SCP w 29–38%. Teraz `rank.rs`
  to uwzględnia. Wagi z pierwszej godziny, sprawdzone na drugiej: +5 do +13%.
* Nadal ok. 40% czasu to czekanie, a ok. 60 razy na 2 h stacji nie było albo
  jej znaku nie dało się odczytać.
* Ile razy wołać (2–5) i ile czekać zmienia mało; jedno wołanie jest wyraźnie
  gorsze (o 15–25%).
* Ludzie, którzy szukali stacji: najszybszy miał w najlepszej połowie godziny
  38 usłyszanych łączności/h. To dolna granica, bo części nie odczytaliśmy.

```
python3 tools/join_words.py 0:n0.jsonl 893:n893.jsonl ... > calosc2.jsonl
contest-companion simulate calosc2.jsonl --rbn rbn40.txt --contest ninea --mycall SQ5TK --goal-points 300 --goal-mults 45 --runs 40 --log
```

## Odpowiedzi w łączności (`qso.rs`, `drill`)

`qso.rs` mówi po każdym nadaniu stacji, co wysłać (znak, raport, znak z raportem,
sam numer, prośba o numer, nic) i czy to pewne. Niepewne to tylko podpowiedź dla
operatora. Nic nie nadaje.

* `SQ5?`, `TK?`, `TK`, `5TK`, `?`, `AGN`: znak. Jedna litera: tylko podpowiedź.
* `NR?`, `AGN`, `?`, `28?`, `27?` po naszym raporcie: numer. `CL?`, `SQ5T?`: znak.
* Inny znak z raportem: cisza. `QSOB4`: koniec. Znak do nas podobny, który jest
  w MASTER.SCP: tylko podpowiedź.
* Po wysłaniu czegokolwiek trzeba wywołać `sent()`, także gdy wysłał operator.

`drill` to wymyślona stacja, która odpowiada, dopytuje i się myli. Częstość zdarzeń
jest **założona**, wzory pytań wzięte z nagrania 9A DX. Przekłamania dekodera
zmierzone na nagraniu: cały znak odczytany w 84% (ponad 25 dB), 66% (12–25 dB), 26%.
20 000 łączności na wiersz, 9A DX, znak SQ5TK:

| odbiór | dobrze i pewnie | źle i pewnie | dobra / zła podpowiedź | dobrze w logu* |
|---|---|---|---|---|
| idealny | 99,3% | 0,0% | 0,7 / 0,0% | 100% |
| mocna stacja | 95,1% | 0,4% | 2,8 / 1,7% | 99% |
| średnia | 88,7% | 1,1% | 6,0 / 4,2% | 99% |
| słaba | 66,4% | 3,7% | 16,6 / 13,4% | 91% |

\* bez `QSOB4`. Podpowiedzi są brane tak, jak są; operator często poprawi.
Dla losowych znaków (`--any-call`) i CQ WW prawie to samo.

* **Prawdziwe odpowiedzi z nagrania** (`tools/answers.py`, `drill --replay`, 506):
  raport lub prośba o numer: pewnie 36%, jako podpowiedź 56%; cisza lub samo
  wołanie 8%, w większości stacja naprawdę odpowiadała komuś innemu. Tyle podpowiedzi
  jest głównie stąd, że przy wycinaniu nie wiadomo, czyj był znak: wołającego
  czy powtórzony przez stację. To zatem dolna granica.
* Symulator nie mierzy czasu reakcji.

## Numery kolejne (`serial.rs`)

Każdy możliwy numer stacji dostaje prawdopodobieństwo: z numerów podsłuchanych
wcześniej (po 046 jest 047 lub trochę więcej, tempo 0,2–3,2 łączności/min), z czasu
od startu (TTC) i z tego, jak dobrze kod Morse'a tego numeru pasuje do odczytu.
Poniżej 90% pewności program prosi o powtórkę, najwyżej dwa razy; potem wpisuje
najbardziej prawdopodobny z oznaczeniem `doubtful`. Bez odczytu nie wpisuje nic.
Tabela w `live` pokazuje przewidywany numer jako `exch ~47`.

`drill --contest ttc`, SQ5TK, po 2500 łączności; `--plain` = bez przewidywania:

| odbiór | zły numer w logu, `--plain` | z przewidywaniem | w tym oznaczony | prośby na łączność |
|---|---|---|---|---|
| mocna stacja | 9,6% | 0,7% | 0,1% | 0,04 |
| średnia | 17,6% | 2,5% | 0,6% | 0,10 |
| słaba | 36,7% | 7,7% | 3,5% | 0,22 |

* Kolumny z błędami to udział w zapisanych numerach, „oznaczony” w łącznościach.
* Dawniej podawane 7/14/27% zmierzono łatwiejszym symulatorem.
* **Założone:** tempo stacji, 70% stacji podsłuchanych wcześniej, co drugi numer
  usłyszany, 5% numerów przypisanych złej stacji, sposób skracania cyfr.
* **Zmierzone:** 2484 strefy z nagrania 9A DX. Cyfry są czytane gorzej niż znaki
  (28 jako `2N`, `2O`, `08`), czasem ginie cała cyfra; symulator i model mają teraz
  tę samą częstość błędów. Odczyty, którym model daje średnio 99%, są dobre w 94%;
  część reszty to numer przypisany złej stacji, przy podsłuchu liczone jako 6%.
* Symulator i model mają podobne założenia, więc wynik jest raczej zbyt dobry.
  Na prawdziwych numerach sprawdzi to dopiero TTC.

## Praca na żywo (`live.rs`)

Lista stacji, wybór klawiszem 1-9, potem podpowiedź, co nadać. Operator nadaje swoim
kluczem i naciska Enter, gdy zaczyna. Klawisze są w README. Łączność wpisuje do logu
tylko operator; log i Cabrillo zapisują się po każdej łączności.

* Ekran: `live/ui.rs` (ratatui). Od 100 kolumn lista i łączność obok siebie, węziej
  na zmianę.
* Podpowiedź liczy się od nowa po każdym słowie. Pokazuje się po 1,5 s ciszy (2,5 s, gdy
  po naszym znaku albo 5NN powinno jeszcze coś przyjść), a od razu,
  gdy stacja nadała nasz znak, raport i pewną wymianę.
* Słowa, które dekoder odda po naciśnięciu Enter, a które skończyły się wcześniej,
  dopisywane są do poprzedniej odpowiedzi. Słowa z czasu naszego nadawania (`--wpm`)
  są pomijane.
* Gdy stacja robi łączność z kimś innym, program czeka na `TU`, `TEST` albo `CQ`.
* Sprawdzone testami i próbą na terminalu ze słowami z nagrania. **Z prawdziwą
  łącznością jeszcze nie:** opóźnienie (ok. 1,5 s dekoder + 1,5 s ciszy) może być za duże.
* **Ćwiczenia** (`--replay slowa.jsonl --iq iq.cs16 --skip MIN`; `practice.rs`,
  `sound.rs`): wybraną stację słychać z nagrania, a od pierwszego wołania zastępuje ją
  wymyślona z `drill`: odpowiada, dopytuje, bierze innych. Słychać też nasze
  nadawanie (500 Hz, stacja 600 Hz). Słowa przychodzą po 1,5 s i z błędami dekodera.
  W TTC strefy z nagrania zamieniane są na ekranie na numery.
* Nagłówek Cabrillo jest uproszczony, przed wysłaniem logu trzeba go przejrzeć.

Dane do pomiarów leżą poza repo (`~/skimmer-nagrania/zawody/` na laptopie:
`cale64.cs16` to całe nagranie zawężone do 64 kHz, `calosc2.jsonl` słowa z niego,
`w*.jsonl` słowa sprzed poprawki, `rbn40.txt`).

## Kilku operatorów (multi-op, plan)

Jeden znak, każdy operator na swoim paśmie, z własną anteną, radiem, komputerem
i filtrem pasmowym. Skimmery wspólne w sieci lokalnej.

* **Jest:** kilka skimmerów w jednym `live` (`--skimmer` kilka razy; stacja słyszana
  przez dwa jest na liście raz) i odsłuch podświetlonej stacji przez skimmer (`net.rs`,
  port słów + 1). Podczas naszego nadawania odsłuch milknie.
* **Głuchnięcie skimmera, policzone na nagraniu 9A DX (40 m, 2 h):** gdy ktoś na tym
  paśmie szuka stacji (nadaje 4,5–7,5 s co 23 s), lista traci 3–4% stacji, dobrych
  odczytów wymiany jest 1282–1012 zamiast 2003. Gdy ktoś woła CQ (połowa czasu):
  267 stacji zamiast 314 i 147 odczytów. Przyjęte: głuchy tylko w czasie nadawania.
* HL2 ma jeden przetwornik na całe widmo, więc silny nadajnik na jednym paśmie może
  ogłuszyć wszystkie. Stąd osobny odbiornik z filtrem na pasmo. **Do zmierzenia.**
* **Dalej:** wspólny log (mały serwer przy skimmerze, TCP, pełna kopia u każdego,
  UDP tylko do znalezienia serwera), rezerwacja stacji, numery kolejne z serwera,
  informacja „nadaję” dla skimmera, spoty z RBN/klastra jako zapas.

## Radio FTX-1 (`rig.rs`, `live --rig PORT [--transmit]`)

Od 2026-12-25. **Na prawdziwym radiu jeszcze niesprawdzone**, tylko w testach i na
sztucznym radiu na porcie pty. Komendy ze sterownika Hamliba (`rigs/yaesu/ftx1`) i z instrukcji
obsługi; oficjalnej instrukcji CAT nie udało się pobrać.

* Wybór stacji stroi radio (`FA`, CW-U, nadawanie na głównym odbiorniku). Bez `--transmit`
  nic więcej.
* `--transmit`: naciśnięcie klawisza wpisuje tekst do pamięci CW nr 5 (`KM5…}`), odczytuje go
  i odtwarza (`KY05`). Kluczuje radio, więc nadanie kończy się samo, także gdy program padnie.
  Linie DTR/RTS nieużywane: przy otwarciu portu mogłyby włączyć nadajnik.
* Zabezpieczenia: Esc i koniec programu przerywają (`KY00`, `TX0`), jedno naciśnięcie to jedno
  nadanie, limit czasu, tylko pasma zawodów, bez częstotliwości latarni NCDXF, kontrola
  częstotliwości, emisji i treści pamięci przed każdym nadaniem. Nic nie czeka na powrót
  połączenia. Program nie włącza BK-IN i nie zmienia mocy.
* **Do sprawdzenia przy radiu, po kolei:** (1) `--rig` bez `--transmit`: czy stroi i czy
  częstotliwość się zgadza (`--rig-offset`); (2) `--transmit` z wyłączonym BK-IN, sam odsłuch:
  tekst, `}` na końcu, odpowiedź na `KM5;`, tempo, Esc; (3) najmniejsza moc i sztuczne
  obciążenie; (4) SWR anteny na każdym paśmie, dopiero potem antena.
* Skimmer (`cat.rs`) czytał już z prawdziwego FTX-1 `FA` i `MD0`, więc te odczyty są pewne.
  Zapis i pamięć CW nie.
* **IC-7300** (`rig/icom.rs`, `--radio ic7300`, 2026-12-25): komendy z tabeli CI-V w instrukcji
  (kopia na manualslib.com). Tekst idzie komendą `17` (do 30 znaków), `17 FF` przerywa.
  Podczas nadawania co 0,2 s czytany jest SWR (`15 12`), powyżej 3 stop. Sprawdzone tylko na
  sztucznym radiu. Do sprawdzenia przy radiu: kolejność cyfr częstotliwości (przyjęta jak we
  wszystkich Icomach), czy przyjmuje spację w tekście (tabela jej nie wymienia), czy przy
  wyłączonym BK-IN słychać odsłuch.
* **HL2** (`--rig HOST:PORT`, port `--tx-port` skimmera): te same klawisze, kluczuje skimmer,
  odsłuch robi program (500 Hz). Sprawdzone ze sztucznym HL2. Zabezpieczenia i kolejność
  prób: `STATUS.md` skimmera, „Nadawanie przez HL2”. Nic nie nadajemy, dopóki nie
  sprawdzimy razem toru antenowego.
* **Później:** SWR z FTX-1 (`RM6`; skala nieznana, zmierzyć), informacja „nadaję” dla
  skimmera.

## Zawody (`contests/*.toml`, `rules.rs`)

Od 2026-12-25 reguły zawodów są w plikach TOML, opis formatu po angielsku:
`contests/README.md`. Pliki są wbudowane w program; własne w
`~/.config/contest-companion/contests/` dodają zawody albo zastępują wbudowane.
`rules.rs` wczytuje je i ma to, co jest algorytmem (skrócone cyfry, prefiks WPX,
kształt DOK-a, stacje HQ). Błąd w pliku zatrzymuje program przy starcie.

Sprawdzone z wersją, która miała reguły w kodzie: 8 zawodów, 5 krajów operatora, ok. 2200
znaków z MASTER.SCP; wymiana, punkty, mnożniki, pasma i godziny co do jednego takie same,
tak samo wyniki `drill`, `report` i `simulate`. Potem poprawiony prefiks Kuby (`CM`)
na liście towarzystw IARU.

Nowe zawody: plik w `contests/`, wpis w `BUILT_IN` w `rules.rs` i test punktów.

2026-12-25 doszły DARC XMAS, CQ WPX CW i IARU HF, z oficjalnych regulaminów (XMAS
i WPX z 2026 r., IARU w wersji 1.21). Wyniki `drill` dla TTC, 9A DX i CQ WW oraz `report`
dla nagrania 9A DX są takie same jak przed zmianą. Na prawdziwym nagraniu tych
zawodów niesprawdzone.

* **XMAS:** mnożnikiem jest DOK i prefiks, na każdym paśmie. Regulamin nie mówi, co
  to jest prefiks: przyjęty jak w WPX. `NM` nie jest mnożnikiem. O specjalnych DOK-ach
  regulamin milczy: program ich nie odczytuje, operator może wpisać (`e`).
* **XMAS:** kto wołał CQ, musi po łączności zmienić częstotliwość, więc po `TU` stacja
  znika z listy (`moves_on`). Nagranie pokaże, czy ludzie się do tego stosują.
  Limitu 20 zmian pasma program nie pilnuje.
* **WPX:** numery do 6000. Powyżej 700 liczone z przybliżeniem (pomijane numery o innej
  długości w kodzie, tylko 8 ostatnich odczytów stacji), żeby ekran się nie zacinał.
* **IARU:** skróty towarzystw z listy na iaru.org, część niesprawdzona u źródła;
  skrót spoza listy operator wpisuje sam. Kto jest stacją HQ: końcówka `HQ` albo NU1AW.
* Nazwy w Cabrillo: CQ-WPX-CW ze strony zawodów, XMAS i IARU-HF z contestcalendar.com.
  Ten sam spis podaje SPDX, a u nas jest SPDXC: do sprawdzenia przed SP DX.

`drill`, SQ5TK, łączności dobrze w logu (reszta: także `QSOB4`):

| odbiór | XMAS (1000) | IARU (1000) | WPX (150) |
|---|---|---|---|
| mocna stacja | 96% | 96% | 93% |
| średnia | 93% | 94% | 95% |
| słaba | 82% | 87% | 78% |

2026-12-25 doszły też SAC, LZ DX, OK/OM DX, Russian DX, HA DX, EUHFC i WAE, z regulaminów
na stronach organizatorów (adresy i daty w plikach). Punkty i mnożniki policzone ręcznie
są w teście `contests_of_neighbours`. Z prawdziwych zawodów nie ma żadnego nagrania.

* **HA DX tylko do ćwiczeń:** regulamin pozwala na klaster, ale zabrania innej
  automatycznej pomocy („special software, AI”). Program pokazuje ostrzeżenie.
* **WAE bez QTC:** program ich nie odczytuje, nie zapisuje i nie liczy. To osobna praca.
* **RDXC:** regulamin nie wymienia prefiksów; przyjęte UA, UA9, UA2 i R1FJ, bez RI1AN.
* **LZ DX:** stacje LZ nie nadają strefy, więc ich strefa nie jest liczona jako mnożnik.
* **EUHFC:** najwyżej 10 zmian pasma i emisji na godzinę, program tego nie liczy.
* Stacje /MM nie są nigdzie liczone (w OK/OM, HA i RDXC dają punkty bez mnożnika).

## Do zrobienia

1. **Kto prowadzi na częstotliwości:** 24% łączności przepada, bo program nie
   zna tam stacji.
2. **TTC 2026-12-29** (nagranie 80 i 40 m w Siedlcach, skimmer podaje wtedy słowa
   na porcie 7373 dla `live`; próba 25.12 udana): sprawdzian odczytu
   numerów kolejnych; wzorcem są jawne logi ze spcwc.pl.
3. Próg pewności numeru (90%) i założenia z `serial.rs` dopasować po TTC.
4. **Próba `live` z operatorem** w prawdziwych zawodach albo na sucho.
5. **Opóźnienie:** odpowiedź trzeba nadać w ok. 1 s, słowa przychodzą po 1,5 s.
6. Nagłówek Cabrillo według regulaminów (nazwa zawodów 9A niesprawdzona), ADIF.
7. Szansa dowołania się (`rank.rs`) jest założona: dopasować do prawdziwych łączności.
8. Na końcu radio: strojenie i kluczowanie.
