# Experiments

Methods and thresholds were chosen with the development split, checked with the validation
split and with photos without labels (only to look at failures). Counts are wrong questions on
the development split unless something else is said; they are comparable within a row, not between rows,
because the engine changed in the meantime.

| Tried | Result | Kept |
|---|---|---|
| Corner markers searched at half size, best ones refined at full size | same finds, a fraction of the time | yes |
| Cubic surface for the bend of the paper | folds and curled corners stay up to half a row off | no |
| B-spline surface, 6 x 12 control points, stiff to soft in six rounds | follows folds | yes |
| The same with 10 x 14 points | follows noise: 257 wrong | no |
| Strips may tilt on their own, always | blurred digit blocks drift | no |
| Tilt only as a second attempt, when the first one is restless | helps curled sheets, no harm seen | yes |
| Moving parts of a block back after a slip by one row, first attempt | helped one photo, made silent errors in others | no |
| The same, kept only when more strips sit on circles and the block's ends agree | validation, real: 45 wrong to 11 | yes |
| Moves in several blocks at once, and whole blocks by a row or a column | distorted photos: 775 wrong to 222 (wave and squeeze), 218 silent to 38; development, real: 16 wrong to 12 | yes |
| Moving a whole block by a row when that explains 40% more circles | solves most slips | yes |
| Check for a grid one column off, then shift and align again | one photo had 63 silent errors before | yes |
| Columns judged by the median picture over all rows, not by circles | question numbers no longer pass for bubbles: +0.45 when a column off, -0.4 and less when right | yes |
| Darkness by mean, inner half, darkest quarter or brightest quarter | the mean is best alone; a mix gave no gain | mean |
| Empty level from the whole page | uneven light: 29 wrong | no |
| Empty level from the same letter in the nearest 40 strips | 21 wrong | yes |
| Pattern compared with empty bubbles, for pencil marks that shine | finds marks as bright as paper | yes |
| Moving every single bubble to the nearest circle | real: 19 wrong to 24-37 on development, 11 to 16-25 on validation, in all five settings | no |
| Letter hidden while the others in the strip and its neighbours above and below are readable | 8 more shiny marks found on both splits, no blank read as marked | yes |
| Marks within 1.5 / 0.75 brightness steps of the limit are undecided | 1.5 withholds far more right answers than wrong ones | 0.75 |
| Refusing sheets where one of four question columns seems a row off | readable crumpled sheets were refused | no |
| The same, but only that column is withheld (`ambiguous`), as a last resort | 3 more of 160 unlabelled photos are read; samples 1855 to 1863 of 1864 | yes |
| Accepting grids that do not come to rest | photos of ruled tables passed for sheets | only with many circles |
| JPEG with a long side of 4000 or more decoded at reduced size | same counts on development and validation, but only 6 photos of the whole set are that large | yes |
| Looking for a slip from a jump of 0.25 rows on, instead of 0.4 | distorted photos (corner, wave, squeeze, blur): 1649 wrong to 1325, silent 45 to 22; same counts on undistorted ones. 0.32: 1581, 0.18: 1362 | 0.25 |
| Jump of 0.1 rows | 1283 wrong, but 47 silent | no |
| Six corrections instead of three (with 0.25); no least gain for a correction (with 0.4) | no difference | no |
| Fitting the bend again from an earlier round after a correction | 3 more wrong on development, 1 on validation (real) | no |
| Darkness of the inner half mixed into the limit for faint marks, 4 mixtures | simulated on strips without a dark mark: at best 1 generated question better, 21 or more real ones worse | no |
| Inner half as a veto or a second chance for faint marks, 185 rules | none better in total than the present rule on development | no |
| Second, looser rule for hidden letters, 500 settings | 1 question in one photo, nothing on validation: that would be learning one photo by heart | no |
| Lines of the table followed at half the darkness, as a last resort | a sheet smeared by motion is read, 160 of 160; refused until then | replaced by the next but one |
| The same for every photo, not as a last resort | 2 more wrong on development | no |
| Frame rejected only above 85% ink instead of 60% | densely printed tables are found; in one unlabelled photo a phone number that was a row off is now right | yes |
| Table as one solid area (gaps closed, thin parts removed), as a last resort | of 15 complete sheets that were refused among 600 unlabelled photos 5 more are read | yes |
| Accepting every sure grid from that last resort | 3 of 9 sheets were read with columns or rows shifted, and a drawn sheet upside down as the other form | no |
| Accepting it only at rest (2 page units) and with every block in place | those four are refused or right, 5 stay | yes |
| Two or three darkness levels for the solid area | one more sheet of 600, up to a quarter more time on refused photos | one level |
| Moving the corners of the two best last-resort positions a row at a time while that finds more circles | of 9 complete sheets that are still refused only 1 then lies right, and one of its four columns stays doubtful; none of them passes the acceptance rule; 1.8 times the time on refused photos | no |
| Circles smeared like the photo as the search pattern | not needed once the position is right | no |
| New forms 101-300: second mark at least 20 deep instead of 17 | development part: 35 wrong to 23, validation part: 29 to 26; one weak second mark in the old development split is lost | yes |
| Where all marks are faint, others need 70% of the depth of the deepest | development part: 23 to 20, validation part: 26 to 25 | yes |
| The same for the deepest one too | same counts, more answers for review | no |
| Second mark at least 22 deep; a lighter bubble near the limit no longer withholds the answer of a darker one, which is then `low_confidence` | development part: 20 wrong to 18, validation part: 25 to 24, fewer answers for review on generated forms, 13% more on real ones; one double mark in the old final split is lost | yes, asked for by the owner |
| The same with a limit of 20 to 40% of the darkest mark | up to 30 real double marks lost on the development part | no |
| No undecided zone around the limit for faint marks | about 10 fewer wrong on the development part, but by guessing | no |
| Limit for faint marks 15, 16, 18 or 19 instead of 17 | 16 and 15 worse on both splits; 18 and 19 better on the new, worse on the old | no |
| Faint marks and traces told apart by 8 measures (depth, core, dark and bright quarter, pattern, letter, spread, second) | 1,363 strips, cross-checked by sheet: 7 errors instead of 11 with depth alone; too little for 8 weights learned from drawn pencil | no |
| Printed sheets held in one hand: a second start whose bend goes through the numbered markers | 18 phone photos: 262 wrong questions to about 95 | yes |
| The same markers also holding the first start | a folded corner pulls its column off its rows | no |
| Lines ruled after every five rows show strips that sit a row off; they are moved back, or withheld | about 95 wrong to 81; before that a wrong but calm grid gave 45 silent errors in one photo | yes |
| The same without asking for clear and regular lines | sheets with a line after every row lose 22 answers | no |
| Faint limit from the darker empty bubbles where it is lower; what only that finds is reported | 81 wrong to 47 on the phone photos; 9 more wrong of 11,003 on the older real ones, none silent | yes |
| Faint limit 15 instead of 17 on top of it | 10 fewer wrong on the phone photos, 11 more on drawn ones | no |
| Paper around single markers as a position | helps drawn corner folds (627 wrong to 469), no real photo | no |
| Crumpled paper: brightness of the paper measured in a ring around every bubble, for all bubbles | crumpled photos 14 wrong to 9, but 8 more on drawn forms and 2 silent errors on real ones | no |
| The same only under sharp shadows; it may take marks away whose letter is visible, never add one | with the next two: crumpled photos 14 wrong to 3, drawn creases 677 to 135 | yes |
| Adding marks that show only without the shadow | a blank answer of a public sample was read as marked | no |
| Distance of ruled lines from the commonest gap, and creases beside a printed line ignored | whole ranges of clear answers are no longer withheld | yes |
| An unusual pattern is no mark where the edge of a shadow crosses the bubble | drawn blanks read as marked: 227 to 54 | yes |
| The same in every shadow, not only at its edge | 10 right answers in shiny pencil lost in one real photo | no |
| Last resort for refused photos: from two or three markers, or a part of the grid that fits, on to the rest | 5 more of 49 refused photos without labels are read, 7 of 77 later on; none of the pictures without a sheet is accepted | yes |
| A strip is surely empty only when all its letters can be seen | 3 of 4 silent errors in a photo with glare reported; about half a flag more per sheet | yes |
| Rows of a block followed one by one from several starts, to find strips that skipped a row or share one | 700 real photos without labels: sheets with silent errors are read right, some sheets with whole columns withheld are read | yes, the next four are part of it |
| The same only in the flat view, or only in the bent one | false alarms, or slips missed | only where both views disagree with the strips |
| Rows beyond both ends of a block compared | without it a whole sheet moved by a row unnoticed | yes |
| The new rows kept when fewer blocks are astray | clean sheets became doubtful as a whole for the sake of ten digits | when fewer strips are withheld |
| Digit rows of the phone number followed too | 508 to 519 of 600 numbers equal the one in the file name | yes |
| A phone number that does not start with 5 is reported as a whole (`startsWith` in the template) | numbers a row off that nobody was told about: 7 to 1 of 600 | yes |
| Fits compared by the circles of the blocks in place, instead of preferring any fit without a doubtful block | one sheet was read half a column off, silently, because the better fit had a doubtful phone number | yes |
| A column with less than 45% of the circles of the best one is reported | 5 of 2,544 columns of real sheets | yes |
| A guessed position counts when at most one large block is doubtful and many circles are found | one refused sheet is read, 160 of 160 by eye; no other refused photo changes | yes |
| Neighbouring columns looked for up to 0.2 columns aside | finds one sheet a column off, but others that were right lose a column, and one gets 14 silent errors | no |
| No search for slipped rows in fits below half of the best sure one | 1,498 of 1,500 photos read alike, 2 better; the slowest photo takes 21 instead of 75 seconds | yes |
| A block is doubted when another fit finds 80% as many circles for it elsewhere | reports a blurred sheet that was read a row off; without a limit 12 right columns are withheld for it | only for fits with few circles: 2 right columns |
| A block is doubted when its rows are suddenly pulled apart and an end strip is on no circles | reports two columns of a sheet whose fold hides a row; one more column of 1,760 sheets is withheld | yes |
| Template of the older sheet corrected by 3 to 6 units, as measured on photos | development, real: 18 wrong to 22, exact sheets 36 to 33 or 35, 11 to 22 more fields for review | no |
| Letters of neighbouring blocks compared, to find a block that is a column off | does not tell right from wrong on photos of the older sheet | no |
| Question numbers compared with those ten rows further on, per block | drawn folds across the page: 336 silent questions to 0, 228 more right; no alarm on sheets read right | yes, with 0.33 (0.30 gave a false alarm) |
| The same for all blocks together | below -0.02 in 320 photos read right, above 0.1 with a hidden row; finds folds near the top that no single block shows | yes |
| A place where no circle is printed puts the strip in doubt | drawn folds down the page: 43 silent questions and 8 digits of the older sheet to 0 | yes |
| The same with a play of a quarter instead of half a radius | 9% of the phone numbers in photos of the older sheet doubted for its inexact print | no |
| A faint trace that dims its letter, and pale marks under the shadow of a crease, are shown to a person | the 2 silent errors of `phone18` and 4 drawn ones to 0; for numbers no gain, and a quarter of the phone numbers were doubted | questions only |
| No search for slipped rows when the strips move far and find little | pictures without a sheet: 220 to 37 seconds at worst; no sheet lost in 1,048 photos | yes |
| A picture in which every field is doubtful and fewer than one in 20 is marked is refused | 3 of 72 drawn tables and lined pages were taken for a sheet, now 0; real sheets that doubtful have at least 36 marks | yes |
| Blocks that were moved back after a hidden row count as certain again | the fold can lie elsewhere than the numbers say: nine silent questions of a drawn sheet, found by an independent audit | no, they stay doubted |
| Row numbers and first letters of a block compared: letters repeat, numbers do not, so a block that lies a letter off shows | folds down the page that swallow a column of bubbles: 38 silent questions in 44 drawn sheets to 3, which are marks inside the fold | yes |
| The same with the middle one of all pairs of letters | many marked A look like a block out of place: a clean photo lost 80 certain answers | no; the best tenth of the letters is used, no alarm in 1,276 blocks of labelled sheets |

Before forms 101-300 arrived, the last rounds gave no further gain on undistorted photos. The 7 wrong questions of the generated
hard forms are marks about as faint as the variation of empty bubbles; the 18 of the real photos have many
single causes: smeared or shiny pencil, blur, shadow edges and disputed labels.

## Tried without measuring to the end

- **A neural network for marks or alignment.** Not built: no label of a real photo has been checked by a
  person, so neither its training nor its gain could be trusted.
- **Hand-written SIMD.** Not built: the profile is dominated by the circle filter and image
  sampling, both already in loops the compiler can vectorise.
