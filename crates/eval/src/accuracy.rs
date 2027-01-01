use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use omr_engine::{Engine, Photo, Status, Template};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{Result, client};

const ROOT: &str = "datasets";

#[derive(Deserialize)]
pub struct Entry {
    pub path: String,
    pub sha256: String,
    pub set: String,
    pub variant: String,
    #[serde(default)]
    pub group: String,
    pub split: String,
    pub kind: String,
    pub difficulty: String,
    #[serde(default)]
    pub label_source: String,
    #[serde(default)]
    pub answers: BTreeMap<String, String>,
    #[serde(default)]
    pub header: BTreeMap<String, Option<String>>,
    #[serde(default)]
    pub human_verified: bool,
}

pub fn manifest() -> Result<Vec<Entry>> {
    let path = format!("{ROOT}/manifest.json");
    let data = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
    Ok(serde_json::from_slice(&data)?)
}

pub fn read(entry: &Entry) -> Result<Vec<u8>> {
    let data = std::fs::read(format!("{ROOT}/{}", entry.path))?;
    let sum: String = Sha256::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if sum != entry.sha256 {
        return Err(format!("photo {} differs from the manifest", entry.id()).into());
    }
    Ok(data)
}

impl Entry {
    /// Names a photo in reports: file names may hold personal data
    fn id(&self) -> &str {
        self.sha256.get(..12).unwrap_or("unknown")
    }

    /// The same for every picture of one filled-in form, whatever set it is in: `group` alone
    /// does not say that a printed form is also there as a drawing
    fn form_key(&self) -> String {
        if self.answers.values().all(String::is_empty) {
            return self.group.clone();
        }
        format!("{:?}{:?}", self.answers, self.header)
    }
}

/// Forms that have pictures in more than one split
fn shared_forms(entries: &[Entry]) -> BTreeSet<String> {
    let mut splits: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for entry in entries.iter().filter(|e| e.kind == "sheet") {
        let known = splits.entry(entry.form_key()).or_default();
        known.insert(&entry.split);
    }
    let shared = splits.into_iter().filter(|(_, splits)| splits.len() > 1);
    shared.map(|(key, _)| key).collect()
}

pub fn check() -> Result<()> {
    let entries = manifest()?;
    entries.par_iter().try_for_each(|e| read(e).map(|_| ()))?;
    println!("{} files match their sha256", entries.len());
    let shared = shared_forms(&entries);
    println!("{} forms have pictures in several splits:", shared.len());
    for key in &shared {
        let mut splits: BTreeMap<&str, usize> = BTreeMap::new();
        for entry in entries.iter().filter(|e| e.form_key() == *key) {
            *splits.entry(&entry.split).or_default() += 1;
        }
        println!("  {splits:?}");
    }
    Ok(())
}

pub struct Options<'a> {
    pub split: &'a str,
    pub url: Option<&'a str>,
    pub only: Option<&'a str>,
    pub out: Option<&'a str>,
    pub errors: bool,
}

/// What was read for one field
#[derive(Clone, Debug, Serialize)]
struct Answer {
    value: String,
    status: String,
    confidence: f64,
}

type Answers = BTreeMap<String, Answer>;

/// What became of one photo
struct Reading {
    /// Name of the template that was chosen, when the source tells
    template: String,
    /// None when no sheet was found
    answers: Option<Answers>,
    milliseconds: f64,
}

/// Not a status of the engine: every digit is certain, but some are blank, for which the API
/// asks a person (`incomplete_field`)
const INCOMPLETE: &str = "incomplete";

/// Worst first: what was not decided must not hide behind a digit that is only unsure
const SEVERITY: [&str; 6] = [
    "ambiguous",
    "multi_marked",
    "low_confidence",
    "blank_low_conf",
    INCOMPLETE,
    "ok",
];

fn worst<'a>(statuses: impl Iterator<Item = &'a str>) -> &'a str {
    let rank = |s: &&str| SEVERITY.iter().position(|known| known == s).unwrap_or(0);
    statuses.min_by_key(rank).unwrap_or("ok")
}

/// Joined fields take the worst status of their digits, as a reviewer would see them
fn join(name: &str, parts: &[&Answer], answers: &mut Answers) {
    let lowest = parts.iter().map(|p| p.confidence).fold(1.0, f64::min);
    let short = parts.iter().any(|p| p.value.trim().is_empty());
    let gap = short.then_some(INCOMPLETE);
    let statuses = parts.iter().map(|p| p.status.as_str()).chain(gap);
    let joined = Answer {
        value: parts.iter().map(|p| p.value.as_str()).collect(),
        status: worst(statuses).to_owned(),
        confidence: lowest,
    };
    answers.insert(name.to_owned(), joined);
}

pub fn templates() -> Result<[Template; 2]> {
    let load = |p: &str| -> Result<Template> {
        Ok(Template::from_json(&serde_json::from_slice(
            &std::fs::read(p)?,
        )?)?)
    };
    Ok([
        load("templates/tyt_v1.json")?,
        load("templates/tyt_v2.json")?,
    ])
}

pub fn status_name(status: Status) -> String {
    serde_json::to_value(status)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub const NAMES: [&str; 2] = ["tyt_v1", "tyt_v2"];

fn read_here(
    data: &[u8],
    templates: &[Template; 2],
    marker: &omr_engine::imaging::Gray,
) -> Option<(usize, Answers)> {
    let photo = Photo::decode(data, 50_000_000).ok()?;
    let known: Vec<&Template> = templates.iter().collect();
    let (k, sheet) = Engine::default()
        .read_any(&photo, &known, Some(marker))
        .ok()?;
    let mut answers: Answers = sheet
        .fields
        .iter()
        .map(|f| {
            let answer = Answer {
                value: f.value.clone(),
                status: status_name(f.status),
                confidence: f64::from(f.confidence),
            };
            (f.label.clone(), answer)
        })
        .collect();
    let strips = answers.clone();
    for (name, labels) in &templates[k].joined {
        let parts: Vec<&Answer> = labels.iter().filter_map(|l| strips.get(l)).collect();
        join(name, &parts, &mut answers);
    }
    Some((k, answers))
}

/// Joined names of both designs and the strips they are made of
const HEADER: [(&str, &str, &str); 3] = [
    ("phone", "PhoneNumber", "phone"),
    ("institution", "KurumNo", "kurum"),
    ("exam_no", "ExamNo", "exam"),
];

fn read_there(url: &str, data: &[u8]) -> Result<Option<(String, Answers)>> {
    let (code, body) = client::process(url, &[data])?;
    // a service that is down or full is no refused photo
    if code != 200 && body["error_code"] != "invalid_image" {
        return Err(format!("HTTP {code}: {}", body["error_code"]).into());
    }
    if body["status"] != "success" {
        return Ok(None);
    }
    let details = &body["field_confidence"];
    let mut answers = Answers::new();
    for (name, value) in body["response"].as_object().into_iter().flatten() {
        let own = |label: &str, detail: &Value| {
            let letters = label.trim_end_matches(|c: char| c.is_ascii_digit());
            name == label
                || HEADER
                    .iter()
                    .any(|h| h.1 == name && letters.trim_end_matches("No") == h.2)
                    && detail.is_object()
        };
        let parts = details
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(l, d)| own(l, d));
        let mut answer = Answer {
            value: value.as_str().unwrap_or_default().to_owned(),
            status: "ok".to_owned(),
            confidence: 1.0,
        };
        let mut short = false;
        for (_, detail) in parts {
            let status = detail["status"].as_str().unwrap_or("ok");
            answer.status = worst([status, answer.status.as_str()].into_iter()).to_owned();
            answer.confidence = answer
                .confidence
                .min(detail["confidence"].as_f64().unwrap_or(1.0));
            short |= detail["bubbles"]
                .as_array()
                .is_some_and(|b| b.iter().all(|b| b["marked"] == false));
        }
        if short && answer.status == "ok" && HEADER.iter().any(|h| h.1 == name) {
            answer.status = INCOMPLETE.to_owned();
        }
        // a higher threshold of the service lets a person look at certain answers as well
        let queue = body["review_queue"].as_array();
        if answer.status == "ok" && queue.is_some_and(|q| q.contains(&json!(name))) {
            answer.status = "queued".to_owned();
        }
        answers.insert(name.clone(), answer);
    }
    let template = body["metadata"]["template"].as_str().unwrap_or("not told");
    Ok(Some((template.to_owned(), answers)))
}

#[derive(Default, Serialize)]
struct Tally {
    /// Photos of sheets, and how many different filled-in forms they show
    sheets: usize,
    forms: usize,
    #[serde(skip)]
    form_keys: BTreeSet<String>,
    sheets_found: usize,
    /// Every labelled question right
    sheets_answers_right: usize,
    /// That, and every labelled identity field too
    sheets_exact: usize,
    /// Exact and nothing on it, labelled or not, asks for a person: done without any help
    sheets_unattended: usize,
    /// At least one question or identity field is wrong and says `ok`
    sheets_silent: usize,
    not_sheets: usize,
    not_sheets_rejected: usize,
    questions: usize,
    questions_correct: usize,
    /// Wrong and not marked for review
    silent_errors: usize,
    /// Wrong answers that are in the review queue, sheets not found included
    reported_errors: usize,
    ambiguous: usize,
    in_review: usize,
    marked: usize,
    marked_correct: usize,
    blank: usize,
    blank_correct: usize,
    multiple: usize,
    multiple_correct: usize,
    /// Questions the sheet has but its labels do not: of a drawn form they are blank, so a mark
    /// found there is wrong; of a real one nothing is known
    unlabelled: usize,
    unlabelled_marked: usize,
    unlabelled_marked_silent: usize,
    /// A blank question that was given an answer, a marked one that was given none
    false_marks: usize,
    missed_marks: usize,
    /// Right, all, wrong without a word, wrong and reported
    header: BTreeMap<String, [usize; 4]>,
    identity_silent: usize,
    identity_reported: usize,
    templates: BTreeMap<String, usize>,
    #[serde(skip)]
    milliseconds: Vec<f64>,
    p50_ms: f64,
    p95_ms: f64,
    slowest_ms: f64,
    /// Correct and all answers per tenth of confidence
    calibration: [[usize; 2]; 10],
}

fn sorted(value: &str) -> String {
    let mut letters: Vec<char> = value.chars().collect();
    letters.sort_unstable();
    letters.into_iter().collect()
}

impl Tally {
    /// Adds one photo and returns what was wrong with it
    fn add(&mut self, entry: &Entry, reading: &Reading) -> Vec<String> {
        let mut errors = Vec::new();
        let read = reading.answers.as_ref();
        self.milliseconds.push(reading.milliseconds);
        *self.templates.entry(reading.template.clone()).or_default() += 1;
        if entry.kind != "sheet" {
            self.not_sheets += 1;
            self.not_sheets_rejected += read.is_none() as usize;
            if read.is_some() {
                errors.push("accepted although it is no complete sheet".to_owned());
            }
            return errors;
        }
        self.sheets += 1;
        self.form_keys.insert(entry.form_key());
        self.forms = self.form_keys.len();
        let mut silent = false;
        self.sheets_found += read.is_some() as usize;
        if read.is_none() {
            errors.push("sheet not found".to_owned());
        }
        for (question, want) in &entry.answers {
            self.questions += 1;
            let answer = read.and_then(|r| r.get(question));
            let undecided = answer.is_none_or(|a| a.status == "ambiguous");
            let got = answer.map_or("", |a| a.value.as_str());
            // Something that was not decided is never right, not even for a blank.
            let correct = !undecided && sorted(got) == sorted(want);
            let reported = answer.is_none_or(|a| a.status != "ok");
            self.questions_correct += correct as usize;
            self.ambiguous += answer.is_some_and(|a| a.status == "ambiguous") as usize;
            self.in_review += reported as usize;
            self.silent_errors += (!correct && !reported) as usize;
            silent |= !correct && !reported;
            self.reported_errors += (!correct && reported) as usize;
            let (all, right) = match want.chars().count() {
                0 => (&mut self.blank, &mut self.blank_correct),
                1 => (&mut self.marked, &mut self.marked_correct),
                _ => (&mut self.multiple, &mut self.multiple_correct),
            };
            *all += 1;
            *right += correct as usize;
            self.false_marks += (want.is_empty() && !got.is_empty()) as usize;
            self.missed_marks += (!want.is_empty() && got.is_empty()) as usize;
            if let Some(answer) = answer {
                let bin = &mut self.calibration[((answer.confidence * 10.0) as usize).min(9)];
                bin[0] += correct as usize;
                bin[1] += 1;
            }
            if !correct && read.is_some() {
                let status = answer.map_or("missing", |a| a.status.as_str());
                errors.push(format!("{question}: want {want:?} got {got:?} {status}"));
            }
        }
        for (label, answer) in read.into_iter().flatten() {
            let is_question = label
                .strip_prefix('q')
                .is_some_and(|n| n.parse::<u32>().is_ok());
            if !is_question || entry.answers.contains_key(label) {
                continue;
            }
            self.unlabelled += 1;
            let is_drawn = entry.label_source == "generated";
            if is_drawn && answer.status == "ambiguous" {
                errors.push(format!("{label}: want nothing, not decided"));
            } else if !answer.value.is_empty() {
                self.unlabelled_marked += 1;
                self.unlabelled_marked_silent += (answer.status == "ok") as usize;
                if is_drawn {
                    silent |= answer.status == "ok";
                    let status = &answer.status;
                    errors.push(format!("{label}: want nothing got a mark {status}"));
                }
            }
        }
        self.sheets_answers_right += errors.is_empty() as usize;
        for (key, want) in &entry.header {
            let Some(want) = want else { continue };
            let name = HEADER
                .iter()
                .find(|h| h.0 == key)
                .map_or(key.as_str(), |h| h.1);
            let answer = read.and_then(|r| r.get(name));
            let correct = answer.is_some_and(|a| a.value == *want && a.status != "ambiguous");
            let reported = answer.is_none_or(|a| a.status != "ok");
            let count = self.header.entry(key.clone()).or_default();
            count[0] += correct as usize;
            count[1] += 1;
            if !correct {
                count[if reported { 3 } else { 2 }] += 1;
                self.identity_silent += !reported as usize;
                self.identity_reported += reported as usize;
                silent |= !reported;
                // identity fields of real people do not belong in a log
                let status = answer.map_or("not found", |a| a.status.as_str());
                errors.push(format!("{key}: wrong, {status}"));
            }
        }
        let certain = read.is_some_and(|r| r.values().all(|a| a.status == "ok"));
        self.sheets_exact += errors.is_empty() as usize;
        self.sheets_unattended += (errors.is_empty() && certain) as usize;
        self.sheets_silent += silent as usize;
        errors
    }

    fn finish(&mut self) {
        self.milliseconds.sort_by(f64::total_cmp);
        let at = |share: f64| {
            let k = (share * self.milliseconds.len() as f64).ceil() as usize;
            let found = self.milliseconds.get(k.max(1) - 1);
            found.map_or(0.0, |ms| ms.round())
        };
        (self.p50_ms, self.p95_ms, self.slowest_ms) = (at(0.5), at(0.95), at(1.0));
    }

    fn print(&self, name: &str) {
        let share =
            |a: usize, b: usize| format!("{a}/{b} ({:.3}%)", 100.0 * a as f64 / b.max(1) as f64);
        println!("\n{name}");
        println!(
            "  photos               {} of {} forms, by template {:?}",
            self.sheets, self.forms, self.templates
        );
        println!(
            "  questions correct    {}",
            share(self.questions_correct, self.questions)
        );
        println!(
            "  exact sheets         {}",
            share(self.sheets_exact, self.sheets)
        );
        println!(
            "  all answers right    {}",
            share(self.sheets_answers_right, self.sheets)
        );
        println!(
            "  exact, no review     {}",
            share(self.sheets_unattended, self.sheets)
        );
        println!(
            "  sheets with a silent error {}, identity fields {} silent {} reported",
            share(self.sheets_silent, self.sheets),
            self.identity_silent,
            self.identity_reported
        );
        println!(
            "  sheets found         {}",
            share(self.sheets_found, self.sheets)
        );
        println!(
            "  other photos refused {}",
            share(self.not_sheets_rejected, self.not_sheets)
        );
        println!(
            "  errors               {} silent, {} reported",
            self.silent_errors, self.reported_errors
        );
        println!(
            "  review queue         {}, of it undecided {}",
            share(self.in_review, self.questions),
            self.ambiguous
        );
        println!(
            "  single {}  blank {}  multiple {}",
            share(self.marked_correct, self.marked),
            share(self.blank_correct, self.blank),
            share(self.multiple_correct, self.multiple)
        );
        println!(
            "  false marks {}  missed marks {}",
            self.false_marks, self.missed_marks
        );
        for (field, [right, all, silent, reported]) in &self.header {
            let right = share(*right, *all);
            println!("  {field:<20} {right}, wrong: {silent} silent {reported} reported");
        }
        println!(
            "  without a label      {} questions, {} marked, {} of them ok",
            self.unlabelled, self.unlabelled_marked, self.unlabelled_marked_silent
        );
        println!(
            "  milliseconds         p50 {} p95 {} slowest {}",
            self.p50_ms, self.p95_ms, self.slowest_ms
        );
        let bins: Vec<String> = self
            .calibration
            .iter()
            .enumerate()
            .filter(|(_, b)| b[1] > 0)
            .map(|(k, b)| format!("{:.1}: {}/{}", k as f64 / 10.0, b[0], b[1]))
            .collect();
        println!("  by confidence        {}", bins.join("  "));
    }
}

pub fn run(options: &Options) -> Result<()> {
    let entries = manifest()?;
    let shared = shared_forms(&entries);
    let entries: Vec<Entry> = entries
        .into_iter()
        .filter(|e| e.split == options.split && options.only.is_none_or(|o| e.path.contains(o)))
        .collect();
    if entries.is_empty() {
        return Err(format!("no photos in split {:?}", options.split).into());
    }
    let templates = templates()?;
    let marker = std::fs::read("templates/omr_marker.jpg")?;
    let marker = omr_engine::imaging::decode(&marker, &Default::default())?.0;
    let one = |entry: &Entry| -> Result<Reading> {
        let data = read(entry)?;
        let start = Instant::now();
        let found = match options.url {
            Some(url) => read_there(url, &data)?,
            None => {
                read_here(&data, &templates, &marker).map(|(k, answers)| (NAMES[k].into(), answers))
            }
        };
        let milliseconds = start.elapsed().as_secs_f64() * 1000.0;
        let (template, answers) = found.map_or(("none".into(), None), |(t, a)| (t, Some(a)));
        Ok(Reading {
            template,
            answers,
            milliseconds,
        })
    };
    let results: Vec<Reading> = match options.url {
        // one at a time: this measures answers, not the server's queue
        Some(_) => entries.iter().map(one).collect::<Result<_>>()?,
        None => entries.par_iter().map(one).collect::<Result<_>>()?,
    };

    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut details = BTreeMap::new();
    for (entry, reading) in entries.iter().zip(&results) {
        // Groups are reported apart: an average of generated and real photos means nothing.
        let mut groups = vec![
            format!("{} ({}/{})", entry.difficulty, entry.set, entry.variant),
            format!("{} (all)", entry.difficulty),
        ];
        if !shared.is_empty() && !shared.contains(&entry.form_key()) {
            groups.push(format!("{} (forms of no other split)", entry.difficulty));
        }
        if entry.human_verified {
            groups.push("real, labels checked by a person".to_owned());
        }
        let mut errors = Vec::new();
        for group in groups {
            errors = tallies.entry(group).or_default().add(entry, reading);
        }
        if options.errors {
            errors.iter().for_each(|e| println!("{} {e}", entry.id()));
        }
        let detail = json!({
            "template": reading.template,
            "ms": reading.milliseconds.round(), "errors": errors,
            "fields": reading.answers.as_ref().map(|answers| {
                // identity values stay out of the report: whether they are right is in `errors`
                let hide = |name: &str| !name.starts_with('q');
                let shown = answers.iter().map(|(name, a)| {
                    let value = if hide(name) { "" } else { a.value.as_str() };
                    (name.clone(), json!([value, a.status, (a.confidence * 1000.0).round() / 1000.0]))
                });
                shown.collect::<serde_json::Map<_, _>>()
            }),
        });
        details.insert(entry.id(), detail);
    }
    tallies.values_mut().for_each(Tally::finish);
    tallies.iter().for_each(|(name, tally)| tally.print(name));
    if !entries.iter().any(|e| e.human_verified) {
        println!("\nNo photo of this split has labels checked by a person.");
    }
    if let Some(out) = options.out {
        let report = json!({"split": options.split, "groups": tallies, "photos": details});
        std::fs::write(out, serde_json::to_vec_pretty(&report)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(answers: &[(&str, &str)]) -> Entry {
        Entry {
            path: String::new(),
            sha256: String::new(),
            set: String::new(),
            variant: String::new(),
            split: String::new(),
            kind: "sheet".into(),
            difficulty: String::new(),
            answers: answers
                .iter()
                .map(|(q, a)| (q.to_string(), a.to_string()))
                .collect(),
            header: BTreeMap::new(),
            human_verified: false,
            group: String::new(),
            label_source: "generated".into(),
        }
    }

    fn reading(answers: Option<Answers>) -> Reading {
        Reading {
            template: String::new(),
            answers,
            milliseconds: 1.0,
        }
    }

    fn answer(value: &str, status: &str) -> Answer {
        Answer {
            value: value.into(),
            status: status.into(),
            confidence: 0.5,
        }
    }

    #[test]
    fn sheets_not_found_and_undecided_answers_count_as_errors() {
        let mut tally = Tally::default();
        let sheet = entry(&[("q1", "A"), ("q2", ""), ("q3", "CA")]);
        tally.add(&sheet, &reading(None));
        assert_eq!(
            (tally.questions, tally.questions_correct, tally.sheets_exact),
            (3, 0, 0)
        );
        let read = Answers::from([
            ("q1".into(), answer("A", "ok")),
            ("q2".into(), answer("", "ambiguous")),
            ("q3".into(), answer("AC", "multi_marked")),
        ]);
        tally.add(&sheet, &reading(Some(read)));
        assert_eq!(
            (tally.questions, tally.questions_correct, tally.sheets_exact),
            (6, 2, 0)
        );
        assert_eq!(
            (
                tally.multiple_correct,
                tally.blank_correct,
                tally.silent_errors
            ),
            (1, 0, 0)
        );
    }

    #[test]
    fn wrong_identities_are_silent_or_reported() {
        let mut sheet = entry(&[("q1", "A")]);
        sheet.header = BTreeMap::from([("phone".into(), Some("5012".into()))]);
        let digits = |values: [&str; 4], status: &str| {
            let parts = values.map(|v| answer(v, "ok"));
            let mut read = Answers::from([("q1".into(), answer("A", status))]);
            join("PhoneNumber", &parts.iter().collect::<Vec<_>>(), &mut read);
            reading(Some(read))
        };
        let mut tally = Tally::default();
        tally.add(&sheet, &digits(["5", "0", "1", "2"], "ok"));
        assert_eq!((tally.sheets_exact, tally.sheets_unattended), (1, 1));
        tally.add(&sheet, &digits(["5", "0", "1", "2"], "low_confidence"));
        assert_eq!((tally.sheets_exact, tally.sheets_unattended), (2, 1));
        tally.add(&sheet, &digits(["5", "0", "1", "3"], "ok"));
        assert_eq!((tally.identity_silent, tally.identity_reported), (1, 0));
        // a blank digit is certain in itself, but the number is short and that is reported
        tally.add(&sheet, &digits(["5", "", "1", "2"], "ok"));
        assert_eq!((tally.identity_silent, tally.identity_reported), (1, 1));
        assert_eq!((tally.sheets_exact, tally.sheets_silent), (2, 1));
        assert_eq!(
            (tally.silent_errors, tally.header["phone"]),
            (0, [2, 4, 1, 1])
        );
    }

    #[test]
    fn a_question_that_is_missing_is_an_error() {
        let mut tally = Tally::default();
        tally.add(&entry(&[("q1", "A")]), &reading(Some(Answers::new())));
        assert_eq!((tally.sheets_exact, tally.reported_errors), (0, 1));
    }

    #[test]
    fn an_undecided_digit_shows_in_the_number() {
        let parts = [
            answer("5", "low_confidence"),
            answer("", "ambiguous"),
            answer("1", "ok"),
        ];
        let mut read = Answers::new();
        join("PhoneNumber", &parts.iter().collect::<Vec<_>>(), &mut read);
        assert_eq!(read["PhoneNumber"].status, "ambiguous");
    }

    #[test]
    fn marks_where_a_drawn_form_has_none_are_errors() {
        let sheet = entry(&[("q1", "A")]);
        let read = Answers::from([
            ("q1".into(), answer("A", "ok")),
            ("q121".into(), answer("C", "ok")),
        ]);
        let mut tally = Tally::default();
        tally.add(&sheet, &reading(Some(read)));
        assert_eq!((tally.unlabelled_marked, tally.sheets_exact), (1, 0));
        assert_eq!((tally.sheets_silent, tally.silent_errors), (1, 0));
    }

    #[test]
    fn a_form_in_two_splits_is_noticed() {
        let split = |answers: &[(&str, &str)], split: &str, group: &str| Entry {
            split: split.into(),
            group: group.into(),
            ..entry(answers)
        };
        let entries = [
            split(&[("q1", "A")], "development", "a"),
            split(&[("q1", "A")], "final", "b"),
            split(&[("q1", "B")], "final", "c"),
            // two blank forms are not the same one
            split(&[("q1", "")], "development", "d"),
            split(&[("q1", "")], "final", "e"),
        ];
        let shared = shared_forms(&entries);
        assert_eq!(
            shared.into_iter().collect::<Vec<_>>(),
            [entries[0].form_key()]
        );
    }
}
