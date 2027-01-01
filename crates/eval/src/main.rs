//! Measures accuracy and speed. See `docs/ACCURACY_REPORT.md` and
//! `docs/PERFORMANCE_REPORT.md` for how the published numbers were made.

mod accuracy;
mod client;
mod load;
mod print;
mod samples;
mod scan;
mod stress;

use std::process::ExitCode;

const HELP: &str = "\
omr-eval check                                   compare dataset files with their sha256
omr-eval accuracy <split> [--url URL] [--only TEXT] [--out FILE] [--errors]
omr-eval samples [--only TEXT] [--overlay]
                                 public sample sheets against their labels
omr-eval stress [--count N] [--seed N] [--only SCENE] [--out FILE] [--keep] [--v3]
                                 drawn sheets of both prints in badly taken photos
omr-eval scan FOLDER --out FILE [--part K --of N]
                                 reads photos without labels, to compare two versions
omr-eval print FORM.pdf TEMPLATE.json            where the print has what the template describes
omr-eval load --url URL [--pid PID] [--concurrency N] [--out FILE]

<split> is development, validation or final. The final split is only for a version that is
finished: never choose a method or a threshold with it.";

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

/// `--name value` from the command line
fn option<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let at = args.iter().position(|a| a == name)?;
    args.get(at + 1).map(String::as_str)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("check") => accuracy::check(),
        Some("accuracy") if args.len() > 1 => accuracy::run(&accuracy::Options {
            split: &args[1],
            url: option(&args, "--url"),
            only: option(&args, "--only"),
            out: option(&args, "--out"),
            errors: args.iter().any(|a| a == "--errors"),
        }),
        Some("samples") => samples::run(
            option(&args, "--only"),
            args.iter().any(|a| a == "--overlay"),
        ),
        Some("stress") => {
            let number = |name| option(&args, name).and_then(|n| n.parse().ok());
            stress::run(&stress::Options {
                count: number("--count").unwrap_or(4),
                seed: number("--seed").unwrap_or(1),
                only: option(&args, "--only"),
                out: option(&args, "--out"),
                keep: args.iter().any(|a| a == "--keep"),
                v3: args.iter().any(|a| a == "--v3"),
            })
        }
        Some("scan") if args.len() > 1 => {
            let number = |name| option(&args, name).and_then(|n| n.parse().ok());
            let part = (number("--part").unwrap_or(0), number("--of").unwrap_or(1));
            scan::run(
                &args[1],
                part,
                option(&args, "--out").unwrap_or("outputs/scan.json"),
            )
        }
        Some("print") if args.len() > 2 => print::run(&args[1], &args[2]),
        Some("load") => load::run(
            option(&args, "--url").unwrap_or("http://127.0.0.1:8080"),
            option(&args, "--pid"),
            option(&args, "--concurrency").and_then(|n| n.parse().ok()),
            option(&args, "--out"),
        ),
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
