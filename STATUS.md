# Stan prac i zadania

Przed rozpoczęciem pracy przeczytaj ten plik, a po zakończeniu zaktualizuj.

Ostatnia aktualizacja: 2026-12-25

## Cel i zasady

Program podpowiada, kogo zawołać, żeby wynik był jak najwyższy, a operator
wybiera i zaczyna każdą łączność. CQ WW 2026 (IX.12) i 9A DX wprost zakazują
robotów: człowiek sam zmienia częstotliwość, woła i loguje. ARRL wymaga, żeby
łączność zaczynali bezpośrednio obaj operatorzy. Regulamin TTC o automatach nie
mówi. **Program na razie nic nie nadaje i nie ma jeszcze wpisywania łączności.**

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
wymiana albo zły znak: łączność się nie liczy. Średnie z 8 losowań:

| słyszą nas | ranking | najgłośniejsze | po kolei | łączności/h (r., n., k.) |
|---|---|---|---|---|
| słabo (30%) | 10435 | 10582 | 7598 | 36, 49, 39 |
| średnio (60%) | 14201 | 11415 | 9738 | 48, 53, 47 |
| dobrze (85%) | 15144 | 13138 | 12125 | 52, 56, 53 |
| średnio, bez związku z siłą u nas | 11392 | 8131 | 8022 | 37, 40, 40 |

* Rozrzut między losowaniami to ok. ±15%, więc „słabo” to remis. Próba na sucho
  po 15 min (wyżej) dawała rankingowi dwa razy więcej: była zbyt prosta.
* **Źle odczytane znaki wyglądają jak rzadkie kraje** (`TI1E`, `C5CQCA`, `N7CW`)
  i ranking wybierał je pierwsze. Znak odczytany raz jest prawdziwy w 45%,
  od trzeciego razu w ok. 80%, spoza MASTER.SCP w 29–38%. Teraz `rank.rs`
  to uwzględnia. Wagi z pierwszej godziny, sprawdzone na drugiej: +5 do +13%.
* Nadal ok. 40% czasu to czekanie, a 77 razy na 2 h stacji nie było albo jej
  znaku nie dało się odczytać (20 razy zły znak). To najlepsze miejsce na poprawę.
* Ile razy wołać (1–5) i ile czekać (15–40 s) zmienia mało, w granicach losu;
  tylko jedno wołanie jest wyraźnie gorsze.
* Ludzie, którzy szukali stacji: najszybszy miał w najlepszej połowie godziny
  38 usłyszanych łączności/h. To dolna granica, bo części nie odczytaliśmy.
* Nagranie dekodowała wersja skimmera, która rozcinała słowa słabszych stacji
  (poprawione 2026-12-25 po symulacji), więc po ponownym dekodowaniu powinno być lepiej.

```
python3 tools/join_words.py 0:w0.jsonl 300:w300.jsonl ... > calosc.jsonl
contest-companion simulate calosc.jsonl --rbn rbn40.txt --contest ninea --mycall SQ5TK --goal-points 300 --goal-mults 45 --runs 8 --log
```

Dane do pomiarów leżą poza repo (`~/skimmer-nagrania/zawody/` na laptopie:
`w*.jsonl`, `rbn40.txt`).

## Do zrobienia

1. **Kto prowadzi na częstotliwości:** 24% łączności przepada, bo program nie
   zna tam stacji.
2. **TTC 2026-12-29** (nagranie 80 i 40 m w Siedlcach): sprawdzian odczytu
   numerów kolejnych; wzorcem są jawne logi ze spcwc.pl.
3. **Przewidywanie numerów** z podsłuchanych wcześniej (046, więc zaraz 047+).
   Do tego: **mniej pustych wyborów**. Zdekodować nagranie od nowa poprawionym
   skimmerem, a potem przewidywać, kiedy stacja znów będzie słuchać.
4. **Symulator łączności** (dalej bez nadawania):
   * `AGN`, `?`, `NR?`, `CL?`, `QRL?`, `QSO B4`;
   * fragment znaku, także bez `?`: `SQ5?`, `TK?`, `TK`. Dwa znaki i więcej:
     odpowiedź pełnym znakiem, jeśli przed chwilą wołaliśmy. Jeden znak: tylko
     podpowiedź. Fragment z jedną pomyloną literą: odpowiedź od trzech znaków;
   * dwie stacje z `TK` w znaku wołające naraz;
   * prowadzący podaje inny pełny znak: milczeć.
   Domyślnie program przygotowuje odpowiedź, a wysyła ją operator klawiszem.
5. **Opóźnienie:** odpowiedź trzeba nadać w ok. 1 s, słowa przychodzą po 1,5 s.
6. Wpisywanie łączności i zapis logu (Cabrillo jest, nazwa zawodów 9A
   w nagłówku niesprawdzona; ADIF brak).
7. Szansa dowołania się (`rank.rs`) jest założona: dopasować do prawdziwych łączności.
8. Na końcu radio: strojenie i kluczowanie.
