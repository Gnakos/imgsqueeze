use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::args::Format;

const SOURCE_EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "tif", "tiff"];

#[derive(Debug, Clone)]
pub struct Job {
    pub source: PathBuf,
    pub target: PathBuf,
    pub source_bytes: u64,
}

pub fn is_source(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| SOURCE_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// Mirrors the source tree under `out_root` when one is given, otherwise the
/// converted file lands next to its original.
pub fn target_for(
    source: &Path,
    input_root: &Path,
    out_root: Option<&Path>,
    format: Format,
) -> PathBuf {
    let with_ext = source.with_extension(format.extension());

    let Some(out_root) = out_root else {
        return with_ext;
    };

    // Anything that is not under the input root (an absolute path passed directly,
    // a symlink target) is flattened to its file name. Joining an absolute path
    // would hand back that absolute path and write outside the output directory.
    match with_ext.strip_prefix(input_root) {
        Ok(relative) => out_root.join(relative),
        Err(_) => out_root.join(with_ext.file_name().unwrap_or_default()),
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

/// True when the target exists and is at least as new as the source. Mtimes are
/// cheap and good enough here - a source edited after its output was written is
/// the only case that matters.
pub fn is_up_to_date(source: &Path, target: &Path) -> bool {
    match (modified(source), modified(target)) {
        (Some(src), Some(dst)) => dst >= src,
        _ => false,
    }
}

pub fn collect(
    root: &Path,
    out_root: Option<&Path>,
    format: Format,
    recursive: bool,
    force: bool,
) -> io::Result<(Vec<Job>, usize)> {
    let mut jobs = Vec::new();
    let mut skipped = 0;
    let mut stack = vec![root.to_path_buf()];

    // A plain file as input is a reasonable thing to pass, so handle it too.
    if root.is_file() {
        if is_source(root) {
            let target = target_for(root, root.parent().unwrap_or(root), out_root, format);
            if force || !is_up_to_date(root, &target) {
                let source_bytes = fs::metadata(root)?.len();
                jobs.push(Job { source: root.to_path_buf(), target, source_bytes });
            } else {
                skipped += 1;
            }
        }
        return Ok((jobs, skipped));
    }

    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            // An unreadable subdirectory shouldn't abort a batch of 4000 files.
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => continue,
            Err(err) => return Err(err),
        };

        for entry in entries.flatten() {
            let path = entry.path();
            let file_type = match entry.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };

            if file_type.is_dir() {
                if recursive && !is_hidden(&path) {
                    stack.push(path);
                }
                continue;
            }

            if !file_type.is_file() || !is_source(&path) {
                continue;
            }

            let target = target_for(&path, root, out_root, format);
            if !force && is_up_to_date(&path, &target) {
                skipped += 1;
                continue;
            }

            let source_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            jobs.push(Job { source: path, target, source_bytes });
        }
    }

    jobs.sort_by(|a, b| a.source.cmp(&b.source));
    Ok((jobs, skipped))
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.starts_with('.'))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_source_extensions_case_insensitively() {
        assert!(is_source(Path::new("a/b/photo.JPG")));
        assert!(is_source(Path::new("photo.jpeg")));
        assert!(is_source(Path::new("photo.png")));
        assert!(!is_source(Path::new("photo.webp")));
        assert!(!is_source(Path::new("photo.svg")));
        assert!(!is_source(Path::new("README")));
    }

    #[test]
    fn target_sits_next_to_the_source_by_default() {
        let target = target_for(
            Path::new("uploads/2026/04/room.jpg"),
            Path::new("uploads"),
            None,
            Format::Webp,
        );

        assert_eq!(target, PathBuf::from("uploads/2026/04/room.webp"));
    }

    #[test]
    fn out_dir_mirrors_the_tree() {
        let target = target_for(
            Path::new("uploads/2026/04/room.jpg"),
            Path::new("uploads"),
            Some(Path::new("dist/img")),
            Format::Avif,
        );

        assert_eq!(target, PathBuf::from("dist/img/2026/04/room.avif"));
    }

    #[test]
    fn a_source_outside_the_root_is_flattened_into_the_out_dir() {
        let target = target_for(
            Path::new("/elsewhere/room.jpg"),
            Path::new("uploads"),
            Some(Path::new("dist")),
            Format::Webp,
        );

        // Never outside dist/, whatever the source path looks like.
        assert_eq!(target, PathBuf::from("dist/room.webp"));
    }

    #[test]
    fn missing_target_is_never_up_to_date() {
        assert!(!is_up_to_date(
            Path::new("Cargo.toml"),
            Path::new("definitely-not-here.webp")
        ));
    }
}
