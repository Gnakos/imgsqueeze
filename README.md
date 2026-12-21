# imgsqueeze

Walks a directory, converts every JPEG and PNG to WebP or AVIF in parallel, and skips
anything whose output is already up to date. Written for the moment a client hands over
a `wp-content/uploads` folder with four thousand images in it.

No crates - standard library only.

## What it does and does not do

It does not decode or encode images itself. It finds the work, decides what still needs
doing, runs `cwebp` or `avifenc` across as many cores as you have, and reports what was
saved. Those encoders are maintained by the people who wrote the formats; a hand-rolled
Rust encoder would be slower and worse, and that is not the interesting part of the
problem anyway.

The interesting parts are: not re-encoding 3,800 files that have not changed, keeping
all cores busy without spawning 4,000 processes, and never writing outside the output
directory.

## Requirements

- Rust 1.70+ to build
- `cwebp` (libwebp) for WebP, `avifenc` (libavif) for AVIF
- `magick` (ImageMagick 7) only if you combine `--format avif` with `--max-width`,
  since `avifenc` has no resize option

```
# Debian/Ubuntu
apt install webp libavif-bin imagemagick
```

## Install

```
cargo install --path .
```

## Usage

```
imgsqueeze <path> [options]
```

| Option | Default | |
| --- | --- | --- |
| `-o, --out <dir>` | alongside source | Mirror the tree under this directory instead |
| `-f, --format <fmt>` | `webp` | `webp` or `avif` |
| `-q, --quality <0-100>` | `82` | Encoder quality |
| `-w, --max-width <px>` | - | Downscale anything wider |
| `-j, --jobs <n>` | CPU count | Parallel encoders |
| `--force` | off | Re-encode even when up to date |
| `--no-recursive` | off | Top directory only |
| `-n, --dry-run` | off | Print the commands, run nothing |
| `--quiet` | off | Summary only |

```
imgsqueeze ./wp-content/uploads
imgsqueeze ./photos -f avif -q 60 -j 4
imgsqueeze ./src/images -o ./dist/images -w 2000
```

Output:

```
[   1/412] photos/2026/04/terrace.jpg -> 184.2 KB  -71%
[   2/412] photos/2026/04/pool.jpg -> 212.8 KB  -68%
...

412 encoded, 3788 skipped, 0 failed in 48.3s
1.8 GB -> 412.6 MB (-77%)
```

## Quality numbers

`--quality` is 0-100 for both formats, so you don't have to remember which one is
inverted. For AVIF it is converted to the 0-63 quantizer `avifenc` expects, where lower
means better - so `-q 100` becomes `--max 0`.

Rough starting points: WebP 80-85 for photos, 90+ for screenshots and anything with
text or flat colour. AVIF can go 10-15 points lower than WebP for the same perceived
quality, which is most of the reason to use it.

## Skipping

A file is skipped when the output exists and its mtime is not older than the source.
Use `--force` after changing quality settings, since the output is up to date as far as
mtimes are concerned but was encoded with the old numbers.

## Notes

- Hidden directories (`.git`, `.cache`) are not descended into.
- An unreadable subdirectory is skipped rather than aborting the run.
- A source path outside the input root is written as a bare file name inside `--out`,
  never at its original absolute path.
- An encoder that produces a zero-byte file is treated as a failure and the file is
  removed, so a half-written output is never left behind to be skipped next run.
- Exit code is 1 if any file failed, so it can gate a build step.

## Tests

```
cargo test
```

Argument parsing, path mapping and the encoder command lines are covered. The encoder
invocations themselves are checked by asserting the built argument list rather than by
running `cwebp` - `--dry-run` is the manual equivalent.

## License

MIT
