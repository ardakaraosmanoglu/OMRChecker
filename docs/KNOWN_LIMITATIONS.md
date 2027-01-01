# Known limitations

## Reading

- **Some complete sheets are refused** (`marker_not_found`): of 600 random photos without labels, 65 were refused. Most of these show no TYT sheet
  or only a part of one, but about 10 are complete sheets, strongly smeared by motion, folded several times or cut by a hard shadow
  (judged by eye). Ask for a new photo.
- **Very blurred or strongly curled photos** are the largest source of errors. One sheet
  of the final test has 32 of its 160 questions wrong. All of them are reported
  (`low_confidence` and similar), none passes as `ok`.
- **Silent errors are possible.** In the photos of the labelled splits there is none among the questions, and one examination number whose unverified
  label contradicts a clear mark. That does not prove that there are none in other photos. An earlier version also had
  sheets among 1,893 real photos without labels whose columns sat a row or an option off without a warning. Those that were found are read right or reported now, see
  [ACCURACY_REPORT.md](ACCURACY_REPORT.md); others like them must be expected. Photos distorted on purpose produce more.
- **Part of a block a row or a column off.** This is looked for, corrected and otherwise reported, and the reported value is then the neighbour's answer. Sharp folds
  are the usual cause. Do not use `low_confidence` values without a look.
- **Hard photos take long.** Half of the photos take about half a second, one in ten more than 6 seconds of one processor core, and the slowest of a
  random 40 took 20: bent sheets and pictures that are refused in the end are tried in many positions. Damaged files can take longer.
- **A sheet bent to an S** that its markers do not show can still have rows off. A drawn one is in the tests: all of it is reported.
- **Photos blurred by motion go to a person almost as a whole.** Their printed row numbers cannot be told apart, so nothing proves that
  the rows are the right ones. In the drawn test the answers were right, but about 100 fields per sheet were `low_confidence`. Hold the
  phone still, or take the photo again when `retake` asks for it.
- **Deep creases** still hide or fake a mark now and then, about 3 fields per sheet in the drawn test. All were reported. Flatten the paper and avoid light from the side.
- **Erased or crossed out marks** that can still be seen may count as a second mark (`multi_marked`). The engine does not guess which one was meant.
- **A very faint mark and a well erased one can be equally dark.** Beside a darker mark it is taken for a trace: the darker one is the
  answer, with status `low_confidence`. A real second mark that faint is therefore missed, but a person is asked. Where it is the only
  one in its row, the answer is withheld (`ambiguous`) or has low confidence. This is the main reason why sheets with many corrections are not read without a single error.
- **A faint mark next to a dark one** is taken for a trace when it has less than about 40% of its darkness.
- **A mark inside a fold cannot be seen.** Where a fold down the page swallows a column of bubbles, a mark there
  can read as a blank answer.
- **Single digits of a number** can be wrong with status `ok` while the number as a whole is reported: a drawn fold gave two such digits beside a
  missing one. Use a number only when its `usable` is true.
- **Dense ruled tables** with cells as large as bubbles can look like a blank TYT sheet. They are refused when nothing in them is certain and hardly anything
  marked; 72 drawn ones were.
- **The older sheet (`tyt_v1`) prints the institution and the examination number as one row of ten digits each.** Order and repeated digits
  cannot be marked there. A number of several digits needs the second sheet.
- `confidence` is an order, not a probability. On the final test every wrong answer had 0.25 or less, but so had many right ones.
- Only printed forms known by a template are read. Handwriting (the name) is not.

## Measurements

- No label of a real photo has been checked by a person. See [ACCURACY_REPORT.md](ACCURACY_REPORT.md).
- The second TYT sheet (`tyt_v2`, with ArUco markers) has been photographed for real only 18 times, from 8 printed sheets with drawn marks.
  The engine was improved with these photos, so they do not prove how it reads new ones.

## Service

- A timeout answers the client, but a sheet that is being read is read to its end; it keeps its worker busy. Measured with 2 workers and a limit of 2
  seconds: after two pictures that take 12 seconds each, a good photo waited 10 seconds. `/api/ready` stays 200 meanwhile. A PDF made to be slow
  can occupy a worker longer than that. Run the service with a CPU limit when strangers can send files.
- The pixel limit covers JPEG and PNG files and rendered PDF pages, not pictures inside a PDF. The memory limit in
  `docker-compose.yml` contains such a file.
- No login, no TLS, no limit per client: that belongs into the proxy in front.
- The queue lives in memory. A restart waits for open requests, a crash loses them.
