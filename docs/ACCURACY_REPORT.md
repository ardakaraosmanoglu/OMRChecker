# Accuracy report

> **Newer measurements:** version of 1 January 2027, all splits, drawn sheets and the service, each before and after:
> [DOGRULUK_RAPORU_2027-01.md](DOGRULUK_RAPORU_2027-01.md) (Turkish). It contains the eighth run of the final split. The text
> below describes the versions it names and is kept as it was.

Measured on 24 December 2026 with the version whose engine sources, imaging sources and templates have the combined
SHA-256 `1627606cfe0372a94dbe873bb708c464b43ccdf4ee25cb275315611b2301b6b5`.

**The final split has been run seven times, and only the first run was fully independent.** After the first one (version
`8710f6ee...`) the kinds of failure in it were known: one refused sheet and one curled sheet read a row off. The engine
was then improved with the development and validation splits and with artificially distorted copies of
their photos. No method or threshold was chosen with the final split, but the knowledge that curled paper is a weak point came
partly from it. The first result is the strictest evidence:

| Run | Version | Real photos | Exact | Silent |
|---|---|---|---|---|
| 1 | `8710f6ee...` | 6635/6869 (96.593%) | 38/43 | 0 |
| 2 | `5110cf48...` | 6817/6869 (99.243%) | 38/43 | 0 |
| 3 | `1ef315eb...` | 6828/6869 (99.403%) | 38/43 | 0 |
| 4 | `4f0034a0...` | 6828/6869 (99.403%) | 38/43 | 0 |
| 5 | `9c03da7b...` | 6828/6869 (99.403%) | 38/43 | 0 |
| 6 | `1627606c...` | 6828/6869 (99.403%) | 38/43 | 0 |
| 7 | `9fa72ea9...`, 30 December, for a report | 6861/6869 (99.884%) | 37/43 | 0 |
| 8 | `9fc48726...` (engine sources), 1 January 2027 | 6861/6869 (99.884%) | 37/43 | 0 |

Run 8 gives the counts of run 7 in every group, with more fields for review. Run 7 was made after the version was finished. It also has 1960/1960 and 8675/8680 for the generated forms, and 13,984/14,000 on
`final101`. The label of one examination number (photo `m028`) and of two questions (`m018` q56, `m026` q59) contradict the photo; they were
not changed.

Between runs 2 and 3 one threshold changed, chosen with distorted development and validation photos. Between 3 and 4 the search for
sheets that would be refused changed; run 4 only checks that nothing got worse. Run 5 does the same
for the two rules about faint marks described below; its counts are those of run 4.
Run 6 follows a decision of the owner: beside a darker mark a faint one is a trace, the darker one is the answer and a person is asked.
That costs one double mark in the hard forms: 8674/8680 and 56/62 instead of 8675/8680 and 57/62.

## Verdict

| Target | Final split | Met |
|---|---|---|
| Question accuracy 99.99% or more | generated 10,634/10,640 (99.944%), real 6,828/6,869 (99.403%); first run 96.593%; fresh photos 2,075/2,080 (99.760%) | **no** |
| Exact normal sheets 99% or more | 14/14 on the old split, but 55/60 (91.667%) on new forms | **no** |
| Exact hard sheets 95% or more | 56/62 (90.323%) on the old split, 32/40 (80.000%) on new forms | **no** |
| Shown with real data verified by people | there is none | **cannot be shown** |

What was reached: in the final split none of the 17,509 questions was wrong without being
reported. Every wrong or missing answer had a status other than `ok`.

## 200 new generated forms (101-300)

Forms 101-300 arrived after version `4f0034a0...` was frozen: 100 TYT and 100 AYT sheets, each as a flat scan and as a
computed camera picture, with labels known from the drawing. As in `omr_50`, levels 1-3 count as normal and 4-5 as hard; this was fixed
before the run. That version read all 400 pictures once, before anyone looked at an error:

| First run, frozen version | Questions, Python | Questions, Rust | Exact sheets, Python | Exact sheets, Rust |
|---|---|---|---|---|
| Normal, 240 pictures | 33,057/33,600 (98.384%) | **33,571/33,600 (99.914%)** | 73/240 (30.4%) | **213/240 (88.750%)** |
| Hard, 160 pictures | 21,278/22,400 (94.991%) | **22,341/22,400 (99.737%)** | 0/160 | **112/160 (70.000%)** |

All sheets were found and no error was silent, for both. **This is the strictest result for generated forms. It is clearly below the
older one (14/14 and 57/62), so the 99% target for normal sheets is not reached either.**

Then the forms were split: half for development, a quarter for validation, a quarter (`final101`) kept back. Only errors of
the first half were looked at one by one. Nearly all are traces of erased marks: taken for a second mark beside a real one, or as dark as the faintest
real marks. Two rules changed, see [EXPERIMENTS.md](EXPERIMENTS.md). The part kept back, run once with the new version:

| `final101`, 100 pictures | Python | Version before | This version |
|---|---|---|---|
| Normal, questions | 8,256/8,400 | 8,393/8,400 | **8,395/8,400 (99.940%)** |
| Normal, exact sheets | 15/60 | 54/60 | **55/60 (91.667%)** |
| Hard, questions | 5,324/5,600 | 5,583/5,600 | **5,587/5,600 (99.768%)** |
| Hard, exact sheets | 0/40 | 28/40 | **32/40 (80.000%)** |
| Silent errors | 0 | 0 | 0 |

The totals of the first run were known when the rules were chosen, the errors in this part were not. `9c03da7b...` was measured here; `1627606c...` gives the same counts. The part is used up now. Two pictures of
one form are not independent of each other: 100 pictures are 50 forms.

## Fresh real photos, measured with the version before

14 photos were drawn at random (seed 20261224) from 2,267 photos that no version had been measured or tuned with. A
language model wrote the labels by looking at the photos, straightened by hand-picked corners and not by the engine. The version was
frozen first, then the labels were fixed and hashed, then each engine ran once. No person has checked them.

| | Python | Rust |
|---|---|---|
| Questions correct, 13 complete sheets | 1899/2080 (91.298%) | **2075/2080 (99.760%)** |
| Exact question answers per sheet | 9/13 | **11/13** |
| Sheets found | 12/13 | **13/13** |
| Errors nobody was told about | 10 | **0** |
| Questions on the sheets that were read | 1899/1920 (98.906%) | 2075/2080 (99.760%) |

The 14th photo cuts off a part of the answers, so it could not be labelled; both refuse it. With all of its 160 questions counted as
wrong the results are 1899/2240 (84.777%) and 2075/2240 (92.634%).

The 5 errors of Rust: two shiny pencil marks reported as blank, two marks that were erased but not cleanly, one that was crossed
out. The last three are reported as `multi_marked`; two of them had been noted as doubtful before the run. Digits were not labelled. Nothing was changed after this run.

**An earlier sample of the same kind** (seed 20261223, 12 sheets) was run once with the version before: 1755/1920 (91.406%), 7/12 exact,
0 silent, against 1751/1920, 8/12, 4 silent for Python. Both refused one sheet that was smeared by motion. That failure was then
analysed, so those sheets are development data now: this version has 1915/1920 on them.

Thirteen sheets are few. One refused sheet would move the result by almost 8 points, and refusals do happen:

| 600 random photos without labels | Version before | This version |
|---|---|---|
| Read | 530 | 535 |
| Refused | 70 | 65 |
| Complete TYT sheets among the refused, by eye | about 15 | about 10 |

("This version" is `4f0034a0...` here; the search has not changed since.)

No photo that was read before is refused now. These 600 were used to improve the search, so 10 in about 545 is a rather optimistic rate.

## Rules of counting

- Every question of every sheet counts. A sheet that was refused has 160 (or 140) wrong questions.
- An answer that was not decided (`ambiguous`) is wrong, also when the question is blank.
- A sheet is exact when all questions and all labelled fields (phone, institution, exam number) are right.
- *Silent*: wrong with status `ok`. *Reported*: wrong with any other status, or a refused sheet.
- 11 questions of the final real sheets have no label because they could not be read by eye. They are not counted.
- Photos that show no complete sheet are not in these numbers; they must be refused.

## Final split

Counts of the fourth run. The sixth, with this version, differs only in the hard forms: 8674/8680, 56/62, several marks 65/67, still none silent.

| | Normal (generated) | Hard (generated) | Real photos, labels **not** verified by a person |
|---|---|---|---|
| Questions correct | 1960/1960 (100%) | 8675/8680 (99.942%) | 6828/6869 (99.403%) |
| Exact sheets | 14/14 (100%) | 57/62 (91.935%) | 38/43 (88.372%) |
| Sheets found | 14/14 | 62/62 | 43/43 (100%) |
| Other photos refused | - | - | 9/9 |
| Errors, silent / reported | 0 / 0 | 0 / 5 | **0** / 41 |
| One mark | 1016/1016 | 4983/4984 | 2157/2175 |
| Blank | 942/942 | 3626/3629 | 4670/4693 |
| Several marks | 2/2 | 66/67 | 1/1 |
| Blank read as marked | 0 | 0 | 23 |
| Marked read as blank | 0 | 1 | 14 |
| Phone, institution, exam number | 14/14 each | 62/62 each | 10/10 each |
| Undecided | 0 | 4 (0.046%) | 1 (0.015%) |
| Fields for review | 0.255% | 10.449% | 5.983% |

**Real photos verified by a person: 0/0.** No such data exists yet.

First run, for comparison: real photos 6635/6869 (96.593%), 38/43 sheets exact, 42/43 found, 0 silent and 234 reported
errors. One refused sheet (160) and one very curled sheet (63) made up most of them.

Now the refused sheet is read with one error, the curled one still has 32. The other 42 sheets
have 9 errors, that is 6,700/6,709 (99.866%).

### Confidence

Correct answers by confidence, final split, all sheets:

| Confidence | Correct |
|---|---|
| 0.0-0.1 | 117/133 (88.0%) |
| 0.1-0.2 | 310/319 (97.2%) |
| 0.2-0.3 | 1,009/1,030 (98.0%) |
| 0.3 and more | 16,027/16,027 (100%) |

It separates well, but it is not a calibrated probability.

## Compared with the Python version

Same photos, same rules, sent to the running Python service. Python filled in a guess for `ambiguous`; the last
column counts those guesses as answers.

| Final split | | Questions | Exact sheets | Silent errors | For review | Questions, guesses counted |
|---|---|---|---|---|---|---|
| Normal | Python | 1947/1960 (99.337%) | 9/14 | 0 | 1.276% | 1960/1960 (100%) |
| | Rust | 1960/1960 (100%) | 14/14 | 0 | 0.255% | 1960/1960 (100%) |
| Hard | Python | 8168/8680 (94.101%) | 1/62 | 0 | 17.373% | 8619/8680 (99.297%) |
| | Rust, run 4 | 8675/8680 (99.942%) | 57/62 | 0 | 10.449% | 8678/8680 (99.977%) |
| Real | Python | 6535/6869 (95.138%) | 35/43 | 4 | 5.459% | 6542/6869 (95.239%) |
| | Rust | 6828/6869 (99.403%) | 38/43 | 0 | 5.983% | 6828/6869 (99.403%) |

On its 29-photo part (`gercek_29`) Rust has 1565/1600 against 1434/1600; in the first run it was behind with 1373.

## Development and validation splits

These were used to build the engine, so they are too optimistic. They are here for comparison.

| | | Questions, Python | Questions, Rust | Exact sheets, Python | Exact sheets, Rust | Silent, Python / Rust |
|---|---|---|---|---|---|---|
| Development | normal | 1669/1680 | 1680/1680 | 6/12 | 12/12 | 0 / 0 |
| | hard | 5045/5320 | 5317/5320 | 0/38 | 35/38 | 0 / 0 |
| | real | 6782/7336 | 7324/7336 | 29/46 | 37/46 | 13 / 0 |
| Validation | normal | 546/560 | 560/560 | 2/4 | 4/4 | 0 / 0 |
| | hard | 2654/2800 | 2797/2800 | 0/20 | 18/20 | 0 / 0 |
| | real | 3302/3667 | 3661/3667 | 10/23 | 17/23 | 4 / 0 |

Public samples of other designs (`omr-eval samples`): 1863 of 1864 fields on 33 sheets. Their labels began as
answers of the old engine; every difference was settled by looking at the picture, the agreements were not all looked at.

Another 160 photos without labels, drawn at random, were used to look at failures: 145 were read, 13 of the 15 refused
ones show no sheet, 1 is cropped, 1 is blurred.

## Distorted photos

Measured with an older version, `1ef315eb...`; not repeated since.

The 69 labelled real photos of the development and validation splits, distorted further, 11,003 questions per row. This
looks for weak points of the alignment; it says nothing about how common such photos are.

| Distortion | Questions, before | Questions, now | Silent errors now |
|---|---|---|---|
| Curl that grows down the page | 99.00% | 99.85% | 3 |
| Wave of almost a row up and down | 95.32% (156 silent) | 99.27% | 4 |
| Rows squeezed together at one place | 97.64% (62 silent) | 99.02% | 9 |
| Corner bent by several rows | 94.52% | 94.30% | 3 |
| Reduced to 1000 pixels | 95.09% | 95.46% | 3 |
| Motion blur | 85.72% | 95.36% | 6 |
| Dark, noisy, uneven light | 96.32% | 96.88% | 3 |

"Before" is the version with the row correction for single blocks. A bent corner got slightly worse, everything else better.
**Silent errors are therefore possible**, although none occurred in the undistorted photos of any split.

## Data

| Set | Photos | Labels |
|---|---|---|
| `omr_50` | 50 generated forms | known from the drawing |
| `omr_zor_02` | 50 generated forms: faint, erased, shifted, shaded; each flat and as a camera picture | known from the drawing |
| `omr_101_300` | 200 generated forms, each flat and as a camera picture | known from the drawing |
| `gercek_100` | 100 phone photos of students' sheets | written by a language model that saw only the photo |
| `gercek_29` | 29 phone photos | the same |

The split goes by a hash of the form's name; all pictures of one form, and two real photos with the
same answers, are in the same split. `datasets/manifest.json` holds the split and a SHA-256 of every file. The photos are
personal data and not in the repository, so the numbers on them can be repeated only by whoever has them.

What weakens the numbers:

- **Real labels are not verified by a person.** On four photos of the first two splits the labels are doubtful: a visible or shiny
  mark is labelled as blank, or the other way round. They were not changed and count as errors.
- Parts of the final split had been measured with the Python version before. The Rust version had not seen them, but the person
  choosing its methods knew the general kinds of errors in these sets.
- Generated forms are cleaner than reality. 100% on them says little about photos.
- The final split is used up, see the top of this page. So are the fresh photos now. The next version needs new ones.

## To prove the target

99.99% allows one error in 10,000 questions. To show it with 95% confidence takes about 30,000
questions without any error: some 200 real sheets whose answers two people wrote down independently, and that no one used
for development.

## Repeating it

```bash
cargo run --release -p omr-eval -- check
cargo run --release -p omr-eval -- accuracy validation --errors
cargo run --release -p omr-eval -- accuracy validation --url http://localhost:8080
cargo run --release -p omr-eval -- samples
```

## Printed sheets photographed with a phone (2026-12-26)

Eight of the forms 101-300 were printed and photographed 18 times with an iPhone, ten of them held in one hand. The answers are those of
the drawn forms; a few marks are so faint that they did not survive printing. **This is a development set**: version `a12660ed...` was made with it.

| | Before (`1627606c...`) | After |
|---|---|---|
| Questions correct | 2,098/2,360 (88.9%) | 2,313/2,360 (98.0%) |
| Sheets lying flat or nearly so, normal (6) | 796/800 | 799/800 |
| Hard sheets, most held in the hand (12) | 1,302/1,560 | 1,514/1,560 |
| Exact sheets | 3/18 | 5/18 |
| Complete phone numbers | 3/18 | 7/18 |
| Silent errors | 4 | 3 |
| Answers for review | 659 | 258 |

The other splits with the new version, wrong questions before and after: development 15 and 22, validation 9 and 11, development101 18 and 18,
validation101 24 and 26. The used-up final splits, for regression only: final 47 and 46, final101 18 and 16. No silent error in any of them.

## Crumpled sheets (2026-12-26)

One crumpled sheet, photographed three times with a phone, showed that shadows of creases passed for second marks and for ruled lines.
Version `3a6a49e5...` takes sharp shadows out. The photos were used to make it (**development set**), and three photos of one sheet are few.
Drawn sheets with 12 random creases each were therefore measured too, 40 of them with creases that no version was tuned with. They have the
shadows of creases, not their bends.

| | Before (`a12660ed...`) | After |
|---|---|---|
| Photos: wrong questions of 360 | 14 | 3 |
| Photos: answers for review | 57 | 27 |
| Drawn, 40 new sheets: wrong fields of 7,200 | 677 | 135 |
| Drawn: silent errors among them | 11 | 0 |

The other splits, wrong questions before and after: phone18 47 and 47, development 22 and 22, validation 11 and 11, development101 18 and 17,
validation101 26 and 21. For regression only: final 46 and 44, final101 16 and 16. No new silent error. Answers for review rose by about 2% on real photos.

## Curled sheets and uneven light in the old photos (2026-12-27)

Version `9fa72ea9...` looks for rows and columns that slipped on bent paper, finds a few more of the photos that were refused, and names faults of a photo.
It was measured on random photos of students' sheets that no earlier version had been made with. **They have no labels.** What can be compared without:

- the phone number, with the number in the file name (only while measuring; the engine never sees names). A difference is not always an error: some
  students wrote another number;
- the sheets where two versions disagree, looked at by eye by the model that wrote the engine, not by an independent person. **Errors that both versions share
  stay hidden this way.**

"Before" is the version of 26 December with one rule more (a strip is empty only when its letters can be seen).

| Before and after | 700 photos | 500 photos | 300 photos | 393 photos |
|---|---|---|---|---|
| Sheets found | 636, 637 | 445, 446 | 291, 291 | 385, 386 |
| Questions for review | 6,469, 6,317 | 4,574, 4,186 | 2,116, 1,900 | 4,152, 4,457 |
| Columns of 40 questions withheld | 56, 54 | 43, 33 | 13, 7 | 43, 51 |
| Phone numbers equal to the file name | 508, 519 of 600 | 348, 349 of 410 | 243, 243 of 272 | 311, 314 of 364 |
| Numbers with digits a row off, not reported | 7, 1 | 3, 1 | 2, 1 | 2, 0 |

None of the four groups is an independent proof for this version: the 700 photos were used to make it, two rules came from the 500, and the last rule came from the 393.
These were the last unused photos.

**Silent errors that no labelled split showed.** The version before had columns read a row or an option off without a warning:

- three of the 636 sheets (36 answers) and two of the 445 (about 15 answers): read right now;
- two of the 385 sheets, folded across, where the fold hides a printed row: the columns are still read a row off, but they are reported now. The values must not be used.

Three tries of this version made or kept such errors as well, and each led to a rule: a column half an option off; a blurred sheet that was wholly a row off,
with about 15 wrong answers; and one of the two folded sheets, where two columns were not reported at first. The first two were new errors that the version before did not have.
All three were found by eye, which is why others like them must be expected.

Looked at in full, for the place of the grid: 20 of the 300 photos (the 17 most curled, 3 that changed) and 12 more of the most curled of the 393. In one blank sheet
two columns are an option off, mostly reported and otherwise read as blank, which they are. No other error without a warning was seen.

Twelve hard sheets were labelled by the same model before it saw the results of an earlier try of this version: 1,252 of 1,274 questions right on eight curled ones
with 4 silent errors, all in one photo with glare, and 639 of 639 on four unevenly lit ones. The rule about hidden letters now reports three of the four.

The labelled splits, questions right before and after: crumpled 357 and 357, phone18 2,313 and 2,318, validation 7,016 and 7,016, development 14,314 and 14,314,
development101 27,983 and 27,983, validation101 13,979 and 13,979. Silent errors: 2 in phone18 as before, none elsewhere. The used-up final splits were not run.
