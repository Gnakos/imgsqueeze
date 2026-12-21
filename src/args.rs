use std::fmt;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Webp,
    Avif,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Webp => "webp",
            Format::Avif => "avif",
        }
    }

    pub fn encoder(self) -> &'static str {
        match self {
            Format::Webp => "cwebp",
            Format::Avif => "avifenc",
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.extension())
    }
}

#[derive(Debug)]
pub struct Args {
    pub input: PathBuf,
    pub output: Option<PathBuf>,
    pub format: Format,
    pub quality: u8,
    pub max_width: Option<u32>,
    pub jobs: usize,
    pub force: bool,
    pub dry_run: bool,
    pub quiet: bool,
    pub recursive: bool,
}

impl Default for Args {
    fn default() -> Self {
        Args {
            input: PathBuf::from("."),
            output: None,
            format: Format::Webp,
            quality: 82,
            max_width: None,
            jobs: 0,
            force: false,
            dry_run: false,
            quiet: false,
            recursive: true,
        }
    }
}

pub const USAGE: &str = "\
Usage: imgsqueeze <path> [options]

Converts every JPEG and PNG under <path> to WebP or AVIF, in parallel.
Files whose output is already newer than the source are skipped.

Options:
  -o, --out <dir>        Write next to a mirrored tree here (default: alongside source)
  -f, --format <fmt>     webp or avif (default: webp)
  -q, --quality <0-100>  Encoder quality (default: 82)
  -w, --max-width <px>   Downscale anything wider than this
  -j, --jobs <n>         Parallel encoders (default: number of CPUs)
      --force            Re-encode even if the output is up to date
      --no-recursive     Only the top directory
  -n, --dry-run          List what would happen
      --quiet            Only print the summary
  -h, --help             This message

Examples:
  imgsqueeze ./wp-content/uploads
  imgsqueeze ./photos -f avif -q 60 -w 2000 -j 4
  imgsqueeze ./src-images -o ./dist/images
";

pub fn parse<I: Iterator<Item = String>>(mut argv: I) -> Result<Option<Args>, String> {
    let mut args = Args::default();
    let mut input: Option<PathBuf> = None;

    while let Some(arg) = argv.next() {
        let mut value = |name: &str| -> Result<String, String> {
            argv.next().ok_or_else(|| format!("{name} needs a value"))
        };

        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "-o" | "--out" => args.output = Some(PathBuf::from(value("--out")?)),
            "-f" | "--format" => {
                args.format = match value("--format")?.to_lowercase().as_str() {
                    "webp" => Format::Webp,
                    "avif" => Format::Avif,
                    other => return Err(format!("unknown format '{other}', expected webp or avif")),
                }
            }
            "-q" | "--quality" => {
                let raw = value("--quality")?;
                let parsed: u8 = raw.parse().map_err(|_| format!("quality '{raw}' is not a number"))?;
                if parsed > 100 {
                    return Err("quality must be between 0 and 100".to_string());
                }
                args.quality = parsed;
            }
            "-w" | "--max-width" => {
                let raw = value("--max-width")?;
                args.max_width = Some(raw.parse().map_err(|_| format!("width '{raw}' is not a number"))?);
            }
            "-j" | "--jobs" => {
                let raw = value("--jobs")?;
                args.jobs = raw.parse().map_err(|_| format!("jobs '{raw}' is not a number"))?;
            }
            "--force" => args.force = true,
            "-n" | "--dry-run" => args.dry_run = true,
            "--quiet" => args.quiet = true,
            "--no-recursive" => args.recursive = false,
            other if other.starts_with('-') => return Err(format!("unknown option '{other}'")),
            other => {
                if input.is_some() {
                    return Err(format!("unexpected second path '{other}'"));
                }
                input = Some(PathBuf::from(other));
            }
        }
    }

    match input {
        Some(path) => {
            args.input = path;
            Ok(Some(args))
        }
        None => Err("no input path given".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(line: &[&str]) -> Result<Option<Args>, String> {
        parse(line.iter().map(|s| s.to_string()))
    }

    #[test]
    fn takes_a_path_and_defaults_the_rest() {
        let args = parse_args(&["./photos"]).unwrap().unwrap();

        assert_eq!(args.input, PathBuf::from("./photos"));
        assert_eq!(args.format, Format::Webp);
        assert_eq!(args.quality, 82);
        assert!(args.recursive);
    }

    #[test]
    fn reads_long_and_short_options() {
        let args = parse_args(&["x", "-f", "avif", "--quality", "60", "-w", "1800", "-j", "3"])
            .unwrap()
            .unwrap();

        assert_eq!(args.format, Format::Avif);
        assert_eq!(args.quality, 60);
        assert_eq!(args.max_width, Some(1800));
        assert_eq!(args.jobs, 3);
    }

    #[test]
    fn help_returns_nothing_to_do() {
        assert!(parse_args(&["--help"]).unwrap().is_none());
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&["x", "--quality", "120"]).is_err());
        assert!(parse_args(&["x", "--quality", "high"]).is_err());
        assert!(parse_args(&["x", "-f", "gif"]).is_err());
        assert!(parse_args(&["x", "--nope"]).is_err());
        assert!(parse_args(&["a", "b"]).is_err());
        assert!(parse_args(&["x", "--out"]).is_err());
    }

    #[test]
    fn format_maps_to_encoder_and_extension() {
        assert_eq!(Format::Webp.encoder(), "cwebp");
        assert_eq!(Format::Avif.extension(), "avif");
    }
}
