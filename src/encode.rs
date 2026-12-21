use std::ffi::OsString;
use std::fs;
use std::io;
use std::process::{Command, Stdio};

use crate::args::{Args, Format};
use crate::scan::Job;

#[derive(Debug)]
pub struct Encoded {
    pub source_bytes: u64,
    pub target_bytes: u64,
}

#[derive(Debug)]
pub enum EncodeError {
    MissingEncoder(&'static str),
    Failed { encoder: &'static str, message: String },
    Io(io::Error),
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EncodeError::MissingEncoder(name) => {
                write!(f, "{name} is not installed or not in PATH")
            }
            EncodeError::Failed { encoder, message } => write!(f, "{encoder}: {message}"),
            EncodeError::Io(err) => write!(f, "{err}"),
        }
    }
}

impl From<io::Error> for EncodeError {
    fn from(err: io::Error) -> Self {
        EncodeError::Io(err)
    }
}

/// Builds the encoder arguments. Kept separate from running them so the exact
/// command line can be asserted in tests and printed by --dry-run.
pub fn command_args(job: &Job, args: &Args) -> Vec<OsString> {
    let mut out: Vec<OsString> = Vec::new();

    match args.format {
        Format::Webp => {
            out.push("-q".into());
            out.push(args.quality.to_string().into());
            out.push("-m".into());
            out.push("6".into());          // slowest/smallest method
            out.push("-metadata".into());
            out.push("none".into());

            if let Some(width) = args.max_width {
                // 0 height tells cwebp to keep the aspect ratio.
                out.push("-resize".into());
                out.push(width.to_string().into());
                out.push("0".into());
            }

            out.push(job.source.clone().into_os_string());
            out.push("-o".into());
            out.push(job.target.clone().into_os_string());
        }
        Format::Avif => {
            // avifenc takes a 0-63 quantizer where lower is better, the inverse
            // of the 0-100 quality everything else uses.
            let qp = ((100 - args.quality as u32) * 63 / 100).min(63);

            out.push("--min".into());
            out.push("0".into());
            out.push("--max".into());
            out.push(qp.to_string().into());
            out.push("--jobs".into());
            out.push("1".into());          // we do our own parallelism
            out.push(job.source.clone().into_os_string());
            out.push(job.target.clone().into_os_string());
        }
    }

    out
}

pub fn encode(job: &Job, args: &Args) -> Result<Encoded, EncodeError> {
    if let Some(parent) = job.target.parent() {
        fs::create_dir_all(parent)?;
    }

    if uses_magick(args) {
        return encode_via_magick(job, args);
    }

    let encoder = args.format.encoder();
    let output = Command::new(encoder)
        .args(command_args(job, args))
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| match err.kind() {
            io::ErrorKind::NotFound => EncodeError::MissingEncoder(encoder),
            _ => EncodeError::Io(err),
        })?;

    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr)
            .lines()
            .last()
            .unwrap_or("encoder failed")
            .trim()
            .to_string();
        return Err(EncodeError::Failed { encoder, message });
    }

    finish(job)
}

fn encode_via_magick(job: &Job, args: &Args) -> Result<Encoded, EncodeError> {
    let width = args.max_width.expect("checked by caller");
    let quality = args.quality.to_string();

    let output = Command::new("magick")
        .arg(&job.source)
        .args(["-auto-orient", "-strip", "-resize"])
        .arg(format!("{width}>"))          // '>' means "only if larger"
        .args(["-quality", &quality])
        .arg(&job.target)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| match err.kind() {
            io::ErrorKind::NotFound => EncodeError::MissingEncoder("magick"),
            _ => EncodeError::Io(err),
        })?;

    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(EncodeError::Failed { encoder: "magick", message });
    }

    finish(job)
}

fn finish(job: &Job) -> Result<Encoded, EncodeError> {
    let target_bytes = fs::metadata(&job.target)?.len();

    if target_bytes == 0 {
        let _ = fs::remove_file(&job.target);
        return Err(EncodeError::Failed {
            encoder: "encoder",
            message: "produced an empty file".to_string(),
        });
    }

    Ok(Encoded { source_bytes: job.source_bytes, target_bytes })
}

pub fn encoder_available(name: &str) -> bool {
    Command::new(name)
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

pub fn describe(job: &Job, args: &Args) -> String {
    if uses_magick(args) {
        let width = args.max_width.expect("checked by uses_magick");
        return format!(
            "magick {} -auto-orient -strip -resize {}> -quality {} {}",
            job.source.display(),
            width,
            args.quality,
            job.target.display()
        );
    }

    let parts: Vec<String> = command_args(job, args)
        .iter()
        .map(|part| part.to_string_lossy().into_owned())
        .collect();

    format!("{} {}", args.format.encoder(), parts.join(" "))
}

/// avifenc has no resize flag, so a width limit for AVIF goes through ImageMagick.
pub fn uses_magick(args: &Args) -> bool {
    args.format == Format::Avif && args.max_width.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn job() -> Job {
        Job {
            source: PathBuf::from("in/room.jpg"),
            target: PathBuf::from("out/room.webp"),
            source_bytes: 1000,
        }
    }

    fn to_strings(parts: Vec<OsString>) -> Vec<String> {
        parts.iter().map(|p| p.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn webp_arguments_include_quality_and_output() {
        let args = Args { quality: 75, ..Args::default() };
        let parts = to_strings(command_args(&job(), &args));

        assert_eq!(parts[0], "-q");
        assert_eq!(parts[1], "75");
        assert!(parts.contains(&"in/room.jpg".to_string()));
        assert!(parts.windows(2).any(|w| w[0] == "-o" && w[1] == "out/room.webp"));
    }

    #[test]
    fn max_width_resizes_keeping_aspect_ratio() {
        let args = Args { max_width: Some(1600), ..Args::default() };
        let parts = to_strings(command_args(&job(), &args));

        let i = parts.iter().position(|p| p == "-resize").expect("resize flag");
        assert_eq!(parts[i + 1], "1600");
        assert_eq!(parts[i + 2], "0");
    }

    #[test]
    fn avif_quality_is_inverted_into_a_quantizer() {
        let high = Args { format: Format::Avif, quality: 100, ..Args::default() };
        let low = Args { format: Format::Avif, quality: 0, ..Args::default() };

        let high_parts = to_strings(command_args(&job(), &high));
        let low_parts = to_strings(command_args(&job(), &low));

        let max_of = |parts: &[String]| {
            let i = parts.iter().position(|p| p == "--max").unwrap();
            parts[i + 1].clone()
        };

        assert_eq!(max_of(&high_parts), "0");
        assert_eq!(max_of(&low_parts), "63");
    }

    #[test]
    fn avif_lets_us_own_the_parallelism() {
        let args = Args { format: Format::Avif, ..Args::default() };
        let parts = to_strings(command_args(&job(), &args));

        assert!(parts.windows(2).any(|w| w[0] == "--jobs" && w[1] == "1"));
    }

    #[test]
    fn describe_starts_with_the_encoder_name() {
        let args = Args::default();
        assert!(describe(&job(), &args).starts_with("cwebp -q 82"));
    }

    #[test]
    fn avif_with_a_width_limit_is_described_as_the_magick_command() {
        let args = Args { format: Format::Avif, max_width: Some(1800), ..Args::default() };

        assert!(uses_magick(&args));
        assert!(describe(&job(), &args).starts_with("magick in/room.jpg"));
        assert!(describe(&job(), &args).contains("-resize 1800>"));
    }

    #[test]
    fn avif_without_a_width_limit_uses_avifenc() {
        let args = Args { format: Format::Avif, ..Args::default() };
        assert!(!uses_magick(&args));
    }
}
