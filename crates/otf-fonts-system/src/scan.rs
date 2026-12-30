//! Walking font directories.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use otf_fonts_core::{Collection, Error, FontData, FontSource};

use crate::Report;
use crate::probe::probe_faces;

/// Where and how far to look.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ScanOptions {
    /// Directories to walk, in order (default: [`font_dirs`]).
    pub dirs: Vec<PathBuf>,
    /// The most font files to read (default 50,000).
    pub max_files: usize,
    /// How deep to descend below each directory (default 16).
    pub max_depth: usize,
    /// Larger files are skipped (default 512 MiB).
    pub max_file_size: u64,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            dirs: font_dirs(),
            max_files: 50_000,
            max_depth: 16,
            max_file_size: 512 << 20,
        }
    }
}

impl ScanOptions {
    /// The platform's font directories, with the default limits.
    pub fn new() -> Self {
        Self::default()
    }

    /// The default limits over `dirs` instead.
    pub fn dirs(dirs: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            dirs: dirs.into_iter().collect(),
            ..Self::default()
        }
    }
}

/// The platform's font directories, the user's first: those that exist and
/// those that might. Missing directories are skipped by the scan.
///
/// - Linux and other Unix: `$XDG_DATA_HOME/fonts` (`~/.local/share/fonts`),
///   `~/.fonts`, and `fonts` in each of `$XDG_DATA_DIRS`
///   (`/usr/local/share`, `/usr/share`).
/// - macOS: `~/Library/Fonts`, `/Library/Fonts`, `/System/Library/Fonts`,
///   `/Network/Library/Fonts`.
/// - Windows: `%LOCALAPPDATA%\Microsoft\Windows\Fonts`, `%WINDIR%\Fonts`.
pub fn font_dirs() -> Vec<PathBuf> {
    let env = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "windows") {
        dirs.extend(env("LOCALAPPDATA").map(|d| d.join("Microsoft").join("Windows").join("Fonts")));
        dirs.push(
            env("WINDIR")
                .or_else(|| env("SystemRoot"))
                .unwrap_or_else(|| PathBuf::from("C:\\Windows"))
                .join("Fonts"),
        );
    } else if cfg!(target_os = "macos") {
        dirs.extend(env("HOME").map(|h| h.join("Library").join("Fonts")));
        dirs.extend(
            [
                "/Library/Fonts",
                "/System/Library/Fonts",
                "/Network/Library/Fonts",
            ]
            .map(PathBuf::from),
        );
    } else {
        let home = env("HOME");
        dirs.extend(
            env("XDG_DATA_HOME")
                .or_else(|| home.as_ref().map(|h| h.join(".local").join("share")))
                .map(|d| d.join("fonts")),
        );
        dirs.extend(home.map(|h| h.join(".fonts")));
        let data_dirs = std::env::var("XDG_DATA_DIRS")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
        dirs.extend(
            data_dirs
                .split(':')
                .filter(|d| !d.is_empty())
                .map(|d| Path::new(d).join("fonts")),
        );
    }
    let mut seen = HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

/// A font file on disk, read in full the first time any of its faces is
/// used and then kept, shared by all its faces.
#[derive(Debug)]
pub struct FileSource {
    path: PathBuf,
    max_size: u64,
    data: OnceLock<Result<FontData, Error>>,
}

impl FileSource {
    /// A source for the file at `path`, refusing files over `max_size`
    /// bytes.
    pub fn new(path: PathBuf, max_size: u64) -> Self {
        Self {
            path,
            max_size,
            data: OnceLock::new(),
        }
    }

    /// The file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl FontSource for FileSource {
    fn load(&self) -> Result<FontData, Error> {
        self.data
            .get_or_init(|| {
                let unavailable =
                    |e: std::io::Error| Error::Unavailable(format!("{}: {e}", self.path.display()));
                let file = File::open(&self.path).map_err(unavailable)?;
                let len = file.metadata().map_err(unavailable)?.len();
                if len > self.max_size {
                    return Err(Error::Unavailable(format!(
                        "{}: {len} bytes is over the {}-byte limit",
                        self.path.display(),
                        self.max_size
                    )));
                }
                let mut data = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
                // `take` guards against a file that grew since it was sized.
                file.take(self.max_size)
                    .read_to_end(&mut data)
                    .map_err(unavailable)?;
                Ok(data.into())
            })
            .clone()
    }
}

fn is_font_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["ttf", "otf", "ttc", "otc"]
            .iter()
            .any(|x| e.eq_ignore_ascii_case(x))
    })
}

pub(crate) fn scan(collection: &mut Collection, options: &ScanOptions) -> Report {
    let mut report = Report::default();
    let mut visited: HashSet<PathBuf> = HashSet::new();
    for root in &options.dirs {
        // Depth-first in name order: a stack of (directory, depth), each
        // directory's entries pushed in reverse.
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            // Canonical paths stop symlink loops and directories reached
            // twice (one dir inside another in the list).
            let Ok(canonical) = dir.canonicalize() else {
                continue;
            };
            if !visited.insert(canonical) {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut paths: Vec<PathBuf> =
                entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
            paths.sort();
            let mut subdirs = Vec::new();
            for path in paths {
                // Follows symlinks: a linked font or font directory counts.
                let Ok(meta) = std::fs::metadata(&path) else {
                    continue;
                };
                if meta.is_dir() {
                    if depth < options.max_depth {
                        subdirs.push((path, depth + 1));
                    }
                    continue;
                }
                if !meta.is_file() || !is_font_file(&path) {
                    continue;
                }
                if report.files >= options.max_files {
                    report.truncated = true;
                    return report;
                }
                report.files += 1;
                if meta.len() > options.max_file_size {
                    report
                        .skipped
                        .push((path, format!("{} bytes is over the limit", meta.len())));
                    continue;
                }
                match add_file(collection, &path, meta.len(), options.max_file_size) {
                    Ok(faces) => report.faces += faces,
                    Err(e) => report.skipped.push((path, e.to_string())),
                }
            }
            stack.extend(subdirs.into_iter().rev());
        }
    }
    report
}

fn add_file(collection: &mut Collection, path: &Path, len: u64, max: u64) -> Result<usize, Error> {
    let mut file = File::open(path).map_err(|e| Error::Unavailable(e.to_string()))?;
    let probes = probe_faces(&mut file, len)?;
    let source = Arc::new(FileSource::new(path.to_owned(), max));
    for (index, probe) in probes.iter().enumerate() {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        collection.add_deferred(probe, source.clone(), index);
    }
    Ok(probes.len())
}
