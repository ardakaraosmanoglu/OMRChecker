//! Latency, throughput, memory and CPU of a running API under a fixed load.

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::accuracy::{manifest, read};
use crate::{Result, client};

/// Photos of every kind in equal parts: the load is the same on every run
const PER_GROUP: usize = 10;
const BULK: usize = 20;

/// Resident memory in MB and CPU seconds of a process
fn usage(pid: &str) -> Option<(f64, f64)> {
    let out = Command::new("ps")
        .args(["-o", "rss=,time=", "-p", pid])
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let mut fields = text.split_whitespace();
    let memory: f64 = fields.next()?.parse().ok()?;
    let time = fields.next()?.replace('-', ":");
    let seconds = time.split(':').try_fold(0.0, |sum, part| {
        part.parse::<f64>().ok().map(|v| sum * 60.0 + v)
    })?;
    Some((memory / 1024.0, seconds))
}

fn phase(
    pid: Option<&str>,
    forms: usize,
    work: impl FnOnce() -> Result<Vec<f64>>,
) -> Result<Value> {
    let running = AtomicBool::new(true);
    let before = pid.and_then(usage);
    let start = Instant::now();
    let (times, peak) = std::thread::scope(|s| {
        let watch = s.spawn(|| {
            let mut peak = 0.0f64;
            while running.load(Ordering::Relaxed) {
                peak = pid.and_then(usage).map_or(peak, |(m, _)| peak.max(m));
                std::thread::sleep(Duration::from_millis(50));
            }
            peak
        });
        let times = work();
        running.store(false, Ordering::Relaxed);
        (times, watch.join().unwrap_or(0.0))
    });
    let wall = start.elapsed().as_secs_f64();
    let mut times = times?;
    times.sort_by(f64::total_cmp);
    let at = |share: f64| {
        let k = (share * times.len() as f64).ceil() as usize;
        (times[k.clamp(1, times.len()) - 1] * 1000.0).round()
    };
    let cpu = match (before, pid.and_then(usage)) {
        (Some((_, a)), Some((_, b))) => Some(b - a),
        _ => None,
    };
    Ok(json!({
        "forms": forms,
        "requests": times.len(),
        "seconds": wall,
        "forms_per_second": forms as f64 / wall,
        "mean_ms": 1000.0 * times.iter().sum::<f64>() / times.len() as f64,
        "p50_ms": at(0.50), "p95_ms": at(0.95), "p99_ms": at(0.99),
        "cpu_seconds_per_form": cpu.map(|c| c / forms as f64),
        "cpu_cores_used": cpu.map(|c| c / wall),
        "peak_memory_mb": pid.map(|_| peak.round()),
    }))
}

pub fn run(
    url: &str,
    pid: Option<&str>,
    concurrency: Option<usize>,
    out: Option<&str>,
) -> Result<()> {
    let entries = manifest()?;
    let mut groups: BTreeMap<(&str, &str), Vec<_>> = BTreeMap::new();
    // the final split stays unseen here too: only its reading times would show, but why look
    for entry in entries
        .iter()
        .filter(|e| e.kind == "sheet" && e.split != "final")
    {
        groups
            .entry((&entry.set, &entry.variant))
            .or_default()
            .push(entry);
    }
    let mut photos = Vec::new();
    for group in groups.values() {
        let step = (group.len() / PER_GROUP).max(1);
        for entry in group.iter().step_by(step).take(PER_GROUP) {
            photos.push(read(entry)?);
        }
    }
    let one = |photo: &[u8]| -> Result<f64> {
        let start = Instant::now();
        let (status, _) = client::process(url, &[photo])?;
        if status != 200 {
            return Err(format!("the server answered {status}").into());
        }
        Ok(start.elapsed().as_secs_f64())
    };
    one(&photos[0])?; // warm up
    let mut report = BTreeMap::new();
    let single = phase(pid, photos.len(), || {
        photos.iter().map(|p| one(p)).collect()
    })?;
    report.insert("1 one after the other", single);

    let clients = concurrency.unwrap_or(8);
    let total = photos.len() * 3;
    let next = AtomicUsize::new(0);
    let parallel = phase(pid, total, || {
        std::thread::scope(|s| {
            let workers: Vec<_> = (0..clients)
                .map(|_| {
                    s.spawn(|| {
                        let mut times = Vec::new();
                        loop {
                            let k = next.fetch_add(1, Ordering::Relaxed);
                            if k >= total {
                                return Ok::<_, crate::Error>(times);
                            }
                            times.push(one(&photos[k % photos.len()])?);
                        }
                    })
                })
                .collect();
            let mut all = Vec::new();
            for worker in workers {
                all.extend(worker.join().map_err(|_| "a client stopped")??);
            }
            Ok(all)
        })
    })?;
    report.insert("2 several clients at once", parallel);

    let step = (photos.len() / BULK).max(1);
    let bulk: Vec<&[u8]> = photos
        .iter()
        .step_by(step)
        .take(BULK)
        .map(Vec::as_slice)
        .collect();
    let together = phase(pid, bulk.len() * 3, || {
        (0..3)
            .map(|_| {
                let start = Instant::now();
                client::process(url, &bulk)?;
                Ok(start.elapsed().as_secs_f64())
            })
            .collect()
    })?;
    report.insert("3 many photos in one request", together);

    let text = serde_json::to_string_pretty(&json!({"clients": clients, "phases": report}))?;
    println!("{text}");
    if let Some(out) = out {
        std::fs::write(out, text)?;
    }
    Ok(())
}
