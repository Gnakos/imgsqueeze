mod args;
mod encode;
mod scan;

use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Instant;

use args::{Args, USAGE};
use encode::{encode, encoder_available, describe, EncodeError};
use scan::Job;

fn main() -> ExitCode {
    let parsed = match args::parse(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("imgsqueeze: {message}");
            eprintln!("Try 'imgsqueeze --help'.");
            return ExitCode::from(2);
        }
    };

    match run(parsed) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("imgsqueeze: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Args) -> Result<usize, String> {
    if !args.input.exists() {
        return Err(format!("{} does not exist", args.input.display()));
    }

    let started = Instant::now();

    let (jobs, skipped) = scan::collect(
        &args.input,
        args.output.as_deref(),
        args.format,
        args.recursive,
        args.force,
    )
    .map_err(|err| format!("could not read {}: {err}", args.input.display()))?;

    if jobs.is_empty() {
        if !args.quiet {
            if skipped > 0 {
                println!("Nothing to do - {skipped} files already up to date.");
            } else {
                println!("No JPEG or PNG files found under {}.", args.input.display());
            }
        }
        return Ok(0);
    }

    if args.dry_run {
        for job in &jobs {
            println!("{}", describe(job, &args));
        }
        println!("\n{} to encode, {skipped} up to date.", jobs.len());
        return Ok(0);
    }

    let encoder = if encode::uses_magick(&args) { "magick" } else { args.format.encoder() };
    if !encoder_available(encoder) {
        return Err(format!("{encoder} is not installed or not in PATH"));
    }

    let total = jobs.len();
    let jobs = Arc::new(Mutex::new(jobs));
    let args = Arc::new(args);
    let done = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::channel::<Outcome>();

    let workers = worker_count(args.jobs);
    let mut handles = Vec::with_capacity(workers);

    for _ in 0..workers {
        let jobs = Arc::clone(&jobs);
        let args = Arc::clone(&args);
        let done = Arc::clone(&done);
        let tx = tx.clone();

        handles.push(thread::spawn(move || {
            loop {
                let job = match jobs.lock().unwrap().pop() {
                    Some(job) => job,
                    None => break,
                };

                let result = encode(&job, &args);
                let position = done.fetch_add(1, Ordering::Relaxed) + 1;
                let _ = tx.send(Outcome { job, result, position });
            }
        }));
    }

    drop(tx);

    let mut saved_from: u64 = 0;
    let mut saved_to: u64 = 0;
    let mut failures = 0;

    for outcome in rx {
        match outcome.result {
            Ok(encoded) => {
                saved_from += encoded.source_bytes;
                saved_to += encoded.target_bytes;

                if !args.quiet {
                    let percent = reduction(encoded.source_bytes, encoded.target_bytes);
                    println!(
                        "[{:>4}/{}] {} -> {}  {}",
                        outcome.position,
                        total,
                        outcome.job.source.display(),
                        human(encoded.target_bytes),
                        percent
                    );
                }
            }
            Err(err) => {
                failures += 1;
                eprintln!("  failed: {} ({})", outcome.job.source.display(), err);

                if matches!(err, EncodeError::MissingEncoder(_)) {
                    break;
                }
            }
        }
    }

    for handle in handles {
        let _ = handle.join();
    }

    let elapsed = started.elapsed();

    println!(
        "\n{} encoded, {} skipped, {} failed in {:.1}s",
        total - failures,
        skipped,
        failures,
        elapsed.as_secs_f64()
    );

    if saved_from > 0 {
        println!(
            "{} -> {} ({})",
            human(saved_from),
            human(saved_to),
            reduction(saved_from, saved_to)
        );
    }

    Ok(failures)
}

struct Outcome {
    job: Job,
    result: Result<encode::Encoded, EncodeError>,
    position: usize,
}

fn worker_count(requested: usize) -> usize {
    if requested > 0 {
        return requested;
    }

    thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
}

fn human(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;

    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    if unit == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else {
        format!("{:.1} {}", value, UNITS[unit])
    }
}

fn reduction(from: u64, to: u64) -> String {
    if from == 0 {
        return "-".to_string();
    }

    let delta = from as f64 - to as f64;
    let percent = delta / from as f64 * 100.0;

    if percent >= 0.0 {
        format!("-{percent:.0}%")
    } else {
        format!("+{:.0}% larger", -percent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_switches_units() {
        assert_eq!(human(512), "512 B");
        assert_eq!(human(2048), "2.0 KB");
        assert_eq!(human(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn reduction_reports_savings_and_regressions() {
        assert_eq!(reduction(1000, 250), "-75%");
        assert_eq!(reduction(1000, 1000), "-0%");
        assert_eq!(reduction(1000, 1200), "+20% larger");
        assert_eq!(reduction(0, 100), "-");
    }

    #[test]
    fn worker_count_honours_an_explicit_request() {
        assert_eq!(worker_count(4), 4);
        assert!(worker_count(0) >= 1);
    }
}
