use crate::{error::AppError, traverse::lossy_path_text};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub const CONFIG_TEMPLATE: &str = include_str!("../config.toml");
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub scan: ScanConfig,
    #[serde(default)]
    pub cleanup: CleanupConfig,
}
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CleanupConfig {
    #[serde(default)]
    pub allowed_output_roots: Vec<PathBuf>,
    #[serde(default)]
    pub policy: CleanupPolicyConfig,
}
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CleanupPolicyConfig {
    #[serde(default)]
    pub min_reclaimable_bytes: u64,
    pub min_inactive_seconds: Option<u64>,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScanConfig {
    #[serde(default = "default_recency")]
    pub recency_seconds: u64,
    pub root: Option<PathBuf>,
    #[serde(default)]
    pub ignore: Vec<String>,
    #[serde(default)]
    pub unignore: Vec<PathBuf>,
    #[serde(default = "default_retention")]
    pub learned_root_retention_days: u32,
}
impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            recency_seconds: 300,
            root: None,
            ignore: vec![],
            unignore: vec![],
            learned_root_retention_days: 30,
        }
    }
}
fn default_recency() -> u64 {
    300
}
fn default_retention() -> u32 {
    30
}
#[derive(Clone, Debug)]
pub struct ConfigPathResolver {
    override_path: Option<PathBuf>,
}
impl ConfigPathResolver {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            override_path: path,
        }
    }
    pub fn path(&self) -> Result<PathBuf, AppError> {
        if let Some(p) = &self.override_path {
            return Ok(p.clone());
        }
        let d = ProjectDirs::from("", "", "cargo-cleanme").ok_or_else(|| {
            AppError::Config("platform config directory is unavailable; use --config".into())
        })?;
        Ok(d.config_dir().join("config.toml"))
    }
}
fn validate_globs<'a>(
    patterns: impl IntoIterator<Item = &'a String>,
    what: &str,
) -> Result<(), AppError> {
    for pattern in patterns {
        globset::Glob::new(pattern)
            .map_err(|e| AppError::Config(format!("invalid {what} glob {pattern:?}: {e}")))?;
    }
    Ok(())
}

/// True when `path` names a symlink whose target does not exist.
///
/// `Path::exists` follows symlinks, so a dangling symlink reads as absent.
/// `load` would silently return defaults and `create_initial` would fail with
/// an opaque "File exists" error; both hide the real problem, a broken
/// config path the operator has to repair.
fn is_dangling_symlink(path: &Path) -> bool {
    !path.exists()
        && fs::symlink_metadata(path)
            .map(|metadata| metadata.file_type().is_symlink())
            .unwrap_or(false)
}

fn dangling_symlink_error(path: &Path) -> AppError {
    AppError::Config(format!(
        "config file {} is a dangling symlink; fix or remove it",
        path.display()
    ))
}

pub fn load(path: &Path) -> Result<Config, AppError> {
    if is_dangling_symlink(path) {
        return Err(dangling_symlink_error(path));
    }
    let mut c = if path.exists() {
        let s = fs::read_to_string(path)
            .map_err(|e| AppError::Config(format!("cannot read {}: {e}", path.display())))?;
        toml::from_str(&s)
            .map_err(|e| AppError::Config(format!("cannot parse {}: {e}", path.display())))?
    } else {
        Config::default()
    };
    if c.scan.recency_seconds == 0 {
        return Err(AppError::Config(
            "scan.recency_seconds must be greater than 0; 0 would disable the inactivity guard that keeps recently used artifacts out of cleanup".into(),
        ));
    }
    if c.scan.recency_seconds > u64::MAX / 1_000_000_000 {
        return Err(AppError::Config("scan.recency_seconds is too large".into()));
    }
    if c.scan.learned_root_retention_days > 3650 {
        return Err(AppError::Config(
            "scan.learned_root_retention_days must be between 0 and 3650".into(),
        ));
    }
    if let Some(p) = &c.scan.root {
        require_absolute(p, "scan.root")?;
    }
    for p in &c.scan.ignore {
        if !Path::new(p).is_absolute() {
            return Err(AppError::Config(format!(
                "ignore pattern must be absolute: {p}"
            )));
        }
    }
    for p in &c.scan.unignore {
        require_absolute(p, "unignore")?;
    }
    for p in &c.cleanup.allowed_output_roots {
        require_absolute(p, "cleanup.allowed_output_roots")?;
    }
    if let Some(seconds) = c.cleanup.policy.min_inactive_seconds
        && seconds > u64::MAX / 1_000_000_000
    {
        return Err(AppError::Config(
            "cleanup.policy.min_inactive_seconds is too large".into(),
        ));
    }
    // Every pattern the scanner and the cleaner compile is validated here, so
    // `config edit` fails exactly as loudly as the next scan/clean would.
    validate_globs(
        c.cleanup
            .policy
            .include
            .iter()
            .chain(&c.cleanup.policy.exclude),
        "cleanup policy",
    )?;
    validate_globs(&c.scan.ignore, "scan.ignore")?;
    // Patterns are matched against canonicalized paths, so a pattern spelled the
    // way the user's own shell shows it (`/tmp/...` where `/tmp` is a symlink)
    // would silently match nothing. Canonicalize each pattern's literal prefix.
    c.scan.ignore = c
        .scan
        .ignore
        .iter()
        .map(|p| canonical_pattern_prefix(p, PatternKind::Glob))
        .collect();
    // `unignore` is a literal absolute path, not a glob, so its canonical
    // spelling is spliced unescaped: escaping it would corrupt the path.
    c.scan.unignore = c
        .scan
        .unignore
        .iter()
        .map(|p| {
            let spelling = lossy_path_text(p);
            PathBuf::from(canonical_pattern_prefix(&spelling, PatternKind::Literal))
        })
        .collect();
    c.cleanup.policy.include = canonical_policy_patterns(&c.cleanup.policy.include);
    c.cleanup.policy.exclude = canonical_policy_patterns(&c.cleanup.policy.exclude);
    // The rewrite above manufactures pattern text that no longer exists in the
    // Revalidate rewritten patterns; filters never authorize ownership.
    validate_globs(&c.scan.ignore, "scan.ignore")?;
    validate_globs(
        c.cleanup
            .policy
            .include
            .iter()
            .chain(&c.cleanup.policy.exclude),
        "cleanup policy",
    )?;
    Ok(c)
}

/// How a pattern-shaped config value is matched, which decides whether its
/// canonical spelling may be bracket-escaped on the way in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PatternKind {
    /// Compiled by `globset`. A canonical directory name carrying a glob
    /// character would be read as a pattern, not as itself.
    Glob,
    /// Compared as a literal path (`scan.unignore` is a literal absolute path by
    /// design, predating glob support).
    Literal,
}

/// Canonical patterns and candidates are both slash-normalized by `globset`.
/// Windows `\` separators therefore become `/`; the separator does not prevent
/// a literal prefix from being escaped and spliced.
fn glob_spelling(path: &Path) -> String {
    let spelling = lossy_path_text(path);
    glob_spelling_with(&spelling, std::path::MAIN_SEPARATOR)
}

/// `separator` is explicit so Windows handling can be tested on Unix; it
/// follows the same separator rule as `globset`.
fn glob_spelling_with(canonical: &str, separator: char) -> String {
    let canonical = if separator == '\\' {
        dereference(canonical)
    } else {
        Cow::Borrowed(canonical)
    };
    canonical.replace(separator, "/")
}

/// Strip the Win32 `\\?\` prefix because its `?` is glob syntax, not part
/// of the path. A verbatim UNC path keeps its two separators.
fn dereference(canonical: &str) -> Cow<'_, str> {
    if let Some(unc) = canonical.strip_prefix(r"\\?\UNC\") {
        return Cow::Owned(format!(r"\\{unc}"));
    }
    match canonical.strip_prefix(r"\\?\") {
        Some(rest) => Cow::Borrowed(rest),
        None => Cow::Borrowed(canonical),
    }
}

/// Escape metacharacters in an already slash-spelled literal path. A
/// backslash is doubled only on Unix; `None` means leave the pattern alone.
fn escape_glob_literal(path: &str) -> Option<String> {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            // `[]]` and `[[]` are single-character classes holding `]` and `[`;
            // globset's class parser accepts a leading `]` as a literal member.
            // `[` and `]` are legal Windows file-name characters, so this is not
            // a Unix-only precaution.
            '*' | '?' | '[' | ']' => {
                out.push('[');
                out.push(c);
                out.push(']');
            }
            '{' | '}' => return None,
            '\\' => out.push_str(r"\\"),
            _ => out.push(c),
        }
    }
    Some(out)
}

/// Canonicalize only the leading literal prefix; preserve the glob suffix.
/// Leave relative, unresolved, dangling-escape, or unescapable prefixes
/// unchanged. Normalize and escape glob prefixes; keep filesystem spelling
/// for literal paths. In a glob prefix a trailing backslash is an escape only
/// off Windows; literal paths trim platform separators only.
fn dangling_trailing_escape(prefix: &str, backslash_escapes: bool) -> bool {
    backslash_escapes && prefix.ends_with('\\')
}

/// After trimming `C:\\`, Windows `C:` is still an absolute drive root
/// although `Path::is_absolute` says drive-relative; it is already canonical.
fn is_windows_drive_root(bare: &str) -> bool {
    bare.len() == 2 && bare.as_bytes()[1] == b':' && bare.as_bytes()[0].is_ascii_alphabetic()
}

/// Cleanup policy globs match canonical workspace roots; rewrite command-line
/// patterns too or symlink-spelled exclusions protect nothing.
pub fn canonical_policy_patterns(patterns: &[String]) -> Vec<String> {
    patterns
        .iter()
        .map(|p| canonical_pattern_prefix(p, PatternKind::Glob))
        .collect()
}

/// Canonicalize a literal path as a whole, returning `None` when the whole
/// spelling does not resolve so the caller can fall back to the prefix cut.
///
/// `scan.unignore` is a literal path, not a glob: a `[` in a directory name is
/// part of the name. Cutting at the first metacharacter would canonicalize
/// only the part before it and leave the directory unresolved.
fn canonical_literal_path(pattern: &str) -> Option<String> {
    // A literal path is never a glob: a trailing backslash on Unix is an
    // ordinary filename character, not an escape. Only platform separators
    // are trimmed.
    let bare = pattern.trim_end_matches(std::path::is_separator);
    if bare.is_empty() || is_windows_drive_root(bare) || !Path::new(bare).is_absolute() {
        return Some(pattern.to_owned());
    }
    let separators = &pattern[bare.len()..];
    let canonical = fs::canonicalize(bare).ok()?;
    let native = lossy_path_text(&canonical);
    if native == bare {
        Some(pattern.to_owned())
    } else {
        Some(format!("{native}{separators}"))
    }
}

fn canonical_pattern_prefix(pattern: &str, kind: PatternKind) -> String {
    if kind == PatternKind::Literal
        && let Some(canonical) = canonical_literal_path(pattern)
    {
        return canonical;
    }
    let cut = pattern.find(['*', '?', '[', '{']).unwrap_or(pattern.len());
    let (prefix, tail) = pattern.split_at(cut);
    // Splitting after a dangling escape would land inside the escape sequence,
    // so the split is refused. A trailing *separator* is not that case.
    if dangling_trailing_escape(prefix, !std::path::is_separator('\\')) {
        return pattern.to_owned();
    }
    // Trailing separators are structural (`…/x/*` means "children of x"), so
    // they are preserved around the canonicalized directory name.
    let bare = prefix.trim_end_matches(['/', '\\']);
    if bare.is_empty() || (!Path::new(bare).is_absolute() && !is_windows_drive_root(bare)) {
        return pattern.to_owned();
    }
    // A drive root (`C:\*`) is already canonical; rewriting it would only add
    // a verbatim prefix or a doubled separator, so it keeps its spelling.
    if is_windows_drive_root(bare) {
        return pattern.to_owned();
    }
    let separators = &prefix[bare.len()..];
    match fs::canonicalize(bare) {
        Ok(canonical) => {
            let native = lossy_path_text(&canonical);
            if native == bare {
                pattern.to_owned()
            } else {
                // Escape canonical directory metacharacters or they change the
                // user's glob match.
                match kind {
                    // A literal path is compared as a `PathBuf`, not compiled,
                    // so escaping it would corrupt the path it names — and its
                    // separators are whatever the filesystem calls them.
                    PatternKind::Literal => format!("{native}{separators}{tail}"),
                    // Normalize separators and escape metacharacters before
                    // splicing a glob prefix.
                    PatternKind::Glob => match escape_glob_literal(&glob_spelling(&canonical)) {
                        Some(literal) => format!("{literal}{separators}{tail}"),
                        None => pattern.to_owned(),
                    },
                }
            }
        }
        Err(_) => pattern.to_owned(),
    }
}

pub fn load_or_create(path: &Path) -> Result<Config, AppError> {
    if is_dangling_symlink(path) {
        return Err(dangling_symlink_error(path));
    }
    if !path.exists() {
        create_initial(path)?;
        // The file was just published; if it is gone now it was deleted in
        // the race window. `load` reads absence as defaults, so return a
        // fatal error rather than silent defaults on a config path.
        if !path.exists() {
            return Err(AppError::Config(format!(
                "config file {} vanished after creation; refusing to use defaults",
                path.display()
            )));
        }
    }
    load(path)
}

/// Ensure a config editor target exists without requiring its current contents to parse.
pub fn ensure_exists(path: &Path) -> Result<(), AppError> {
    if is_dangling_symlink(path) {
        return Err(dangling_symlink_error(path));
    }
    if !path.exists() {
        create_initial(path)?;
    }
    Ok(())
}
fn require_absolute(p: &Path, field: &str) -> Result<(), AppError> {
    if !p.is_absolute() {
        Err(AppError::Config(format!(
            "{field} must be absolute: {}",
            p.display()
        )))
    } else {
        Ok(())
    }
}
/// Preserve the original error kind for race handling and include the
/// failed step in diagnostics.
static STAGING_NONCE: AtomicU64 = AtomicU64::new(0);

fn step_error(step: &str, e: std::io::Error) -> std::io::Error {
    std::io::Error::new(e.kind(), format!("{step} failed: {e}"))
}

/// Format a staging-cleanup warning with human-unsafe characters escaped.
fn staging_cleanup_warning(path: &Path, error: &std::io::Error) -> String {
    let message = format!(
        "cargo-cleanme: could not remove staging file {}: {error}",
        path.display()
    );
    crate::report::escape_path_text(&message).into_owned()
}

fn create_initial(path: &Path) -> Result<(), AppError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| step_error("creating the config directory", e))?;
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    if !parent.exists() {
        return Err(AppError::Config(format!(
            "config directory is unavailable: {}",
            parent.display()
        )));
    }
    let file_name = path
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_else(|| std::ffi::OsString::from("config.toml"));
    // The process nonce separates concurrent threads; the attempt suffix
    // handles stale names if the OS reuses a crashed process's PID.
    for attempt in 0..100 {
        let nonce = STAGING_NONCE.fetch_add(1, Ordering::Relaxed);
        let mut temp_name = file_name.clone();
        temp_name.push(format!(".tmp.{}.{}.{}", std::process::id(), nonce, attempt));
        let temp = parent.join(temp_name);
        let created = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp);
        let mut f = match created {
            Ok(f) => f,
            // A genuine permissions problem still hard-fails: with the nonce,
            // Trust the syscall result: probing `temp.exists()` races with
            // winner cleanup. Only `AlreadyExists` means a lost race; other
            // errors, including permission failures, remain fatal.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(AppError::Io(step_error("creating a staging file", e))),
        };
        let write_result: std::io::Result<()> = (|| {
            f.write_all(CONFIG_TEMPLATE.as_bytes())
                .map_err(|e| step_error("writing the staging file", e))?;
            f.sync_all()
                .map_err(|e| step_error("flushing the staging file", e))?;
            drop(f);
            // Creating the final link is atomic and never overwrites a
            // concurrent winner. Both names are siblings on the same volume.
            match fs::hard_link(&temp, path) {
                Ok(()) => {}
                // When hard links are unsupported, publish with exclusive
                // `create_new`. A crash may leave truncated contents, which
                // loading rejects rather than treating as defaults.
                Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {
                    // On write failure remove only this process's partial
                    // destination, so it cannot be mistaken for a winner.
                    let mut published = fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(path)
                        .map_err(|e| step_error("publishing the config", e))?;
                    let written = published
                        .write_all(CONFIG_TEMPLATE.as_bytes())
                        .and_then(|()| published.sync_all());
                    if let Err(e) = written {
                        drop(published);
                        let _ = fs::remove_file(path);
                        return Err(step_error("writing the config", e));
                    }
                }
                Err(e) => return Err(step_error("publishing the config", e)),
            }
            // Staging cleanup failure must not become a masked success: the
            // publish above already succeeded, so warn loudly and keep Ok.
            if let Err(e) = fs::remove_file(&temp) {
                crate::output::stderr_line(&staging_cleanup_warning(&temp, &e));
            }
            Ok(())
        })();
        if let Err(e) = write_result {
            let _ = fs::remove_file(&temp);
            // A regular destination is complete: publication links a synced
            // staging file atomically. This filesystem check is stable and
            // independent of platform-specific lost-race error kinds.
            if path.is_file() {
                return Ok(());
            }
            // A destination that exists but is not a regular file is still
            // refused: "exists" must not become "acceptable". `exists` follows
            // symlinks, so a dangling symlink is present only to
            // `symlink_metadata`.
            if fs::symlink_metadata(path).is_ok() {
                return Err(AppError::Config(format!(
                    "refusing to replace non-file config {}: {e}",
                    path.display()
                )));
            }
            return Err(AppError::Io(e));
        }
        return Ok(());
    }
    Err(AppError::Config(format!(
        "could not create a temporary config beside {}",
        path.display()
    )))
}
pub fn show(config: &Config) -> Result<String, AppError> {
    toml::to_string_pretty(config).map_err(|e| AppError::Config(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serialize paths through `toml` so Windows backslashes and glob
    /// brackets remain valid literal string content.
    fn toml_string(value: &str) -> String {
        toml::Value::String(value.to_owned()).to_string()
    }

    #[cfg(unix)]
    #[test]
    fn patterns_are_canonicalized_so_exclusions_actually_apply() {
        // Patterns are matched against canonicalized paths, so a pattern
        // spelled the way the shell shows the path matches nothing - an
        // exclusion that silently excludes nothing.
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let real = d.path().join("real");
        fs::create_dir_all(real.join("workspace")).unwrap();
        let link_parent = d.path().join("link");
        fs::create_dir_all(&link_parent).unwrap();
        let link = link_parent.join("real");
        symlink(&real, &link).unwrap();
        assert_ne!(
            link.display().to_string(),
            real.display().to_string(),
            "the fixture needs a non-canonical spelling"
        );

        let config = d.path().join("config.toml");
        let shell_spelled = format!("{}/*", link.display());
        fs::write(
            &config,
            format!(
                "[scan]\nignore = [{}]\n[cleanup.policy]\nexclude = [{}]\n",
                toml_string(&shell_spelled),
                toml_string(&shell_spelled)
            ),
        )
        .unwrap();
        let loaded = load(&config).unwrap();
        let canonical_prefix = fs::canonicalize(&real).unwrap();
        assert_eq!(
            loaded.scan.ignore,
            vec![format!("{}/*", canonical_prefix.display())]
        );
        assert_eq!(
            loaded.cleanup.policy.exclude,
            vec![format!("{}/*", canonical_prefix.display())]
        );

        // A pattern with no glob metacharacter, and one that does not resolve,
        // keep their spelling (the latter still matches nothing, by definition).
        fs::write(
            &config,
            format!(
                "[cleanup.policy]\nexclude = [{}]\n",
                toml_string(&link.display().to_string())
            ),
        )
        .unwrap();
        assert_eq!(
            load(&config).unwrap().cleanup.policy.exclude,
            vec![canonical_prefix.display().to_string()]
        );
        fs::write(
            &config,
            format!(
                "[cleanup.policy]\nexclude = [{}]\n",
                toml_string(&format!("{}/does/not/exist/*", link.display()))
            ),
        )
        .unwrap();
        assert_eq!(
            load(&config).unwrap().cleanup.policy.exclude,
            vec![format!("{}/does/not/exist/*", link.display())]
        );
        // A relative pattern is never resolved against the process CWD.
        assert_eq!(
            canonical_pattern_prefix("relative/*", PatternKind::Glob),
            "relative/*",
            "relative patterns keep their spelling"
        );
    }

    // Unix-only: this requires a changed canonical spelling; Windows is
    // covered by its platform-specific end-to-end test.
    #[cfg(unix)]
    #[test]
    fn a_canonical_spelling_cannot_inject_glob_characters() {
        use std::os::unix::fs::symlink;
        // The canonical prefix must be escaped and revalidated so directory
        // metacharacters cannot change the user-named match.
        let d = tempfile::tempdir().unwrap();
        // Production canonicalizes a pattern's prefix before splicing it, so
        // the candidate it is matched against is always the *canonical*
        // spelling. On macOS the temporary directory sits under a symlinked
        // prefix (`/var` -> `/private/var`), so `tempdir()` and
        // `fs::canonicalize` disagree about the first path segment and the
        // fixture tested two different directories. Deriving every path from
        // the canonical root is what makes this case test the same thing on
        // every lane.
        let base = fs::canonicalize(d.path()).unwrap();
        let real = base.join("real[abc]");
        fs::create_dir_all(&real).unwrap();
        for sibling in ["reala", "realb"] {
            fs::create_dir_all(base.join(sibling)).unwrap();
        }
        let link = base.join("link");
        symlink(&real, &link).unwrap();
        assert_ne!(
            link.display().to_string(),
            real.display().to_string(),
            "premise: the fixture needs a spelling that is not the canonical one, \
             or the rewrite never has a bracketed name to splice"
        );

        let config = base.join("config.toml");
        fs::write(
            &config,
            format!(
                "[scan]\nignore = [{}]\n",
                toml_string(&format!("{}/*", link.display()))
            ),
        )
        .unwrap();
        let ignore = load(&config).unwrap().scan.ignore;
        assert_eq!(ignore.len(), 1);
        // The compiled pattern must match the tree the user named...
        let matcher = globset::Glob::new(&ignore[0]).unwrap().compile_matcher();
        assert!(
            matcher.is_match(format!("{}/proj", real.display())),
            "the named tree must still match: {}",
            ignore[0]
        );
        // ...and nothing else.
        for sibling in ["reala", "realb"] {
            assert!(
                !matcher.is_match(format!("{}/{}/proj", base.display(), sibling)),
                "{} must not be pruned by {}",
                sibling,
                ignore[0]
            );
        }
        // `unignore` is a literal path, so its canonical spelling is spliced
        // unescaped: escaping it would corrupt the path it names.
        let literal =
            canonical_pattern_prefix(&format!("{}/*", link.display()), PatternKind::Literal);
        assert_eq!(literal, format!("{}/*", real.display()));
        // A spelling with no portable escape is left exactly as written.
        let braces = base.join("a{b}c");
        fs::create_dir_all(&braces).unwrap();
        let brace_link = base.join("bracelink");
        symlink(&braces, &brace_link).unwrap();
        let written = format!("{}/*", brace_link.display());
        assert_eq!(
            canonical_pattern_prefix(&written, PatternKind::Glob),
            written,
            "a `{{` in the canonical spelling cannot be escaped, so the pattern is untouched"
        );
    }

    // Unix-only, and the gate is the subject: the canonical spelling must
    // differ from what the operator wrote, which needs a second name for one
    // directory. Every canonical path on Windows carries backslashes, so the
    // glob rewrite is a no-op there.
    #[cfg(unix)]
    #[test]
    fn a_command_line_policy_pattern_is_canonicalized_like_a_configured_one() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let real = base.join("real/proj");
        fs::create_dir_all(&real).unwrap();
        let link = base.join("link");
        symlink(base.join("real"), &link).unwrap();
        assert_ne!(
            link.display().to_string(),
            real.display().to_string(),
            "premise: the fixture needs a spelling that is not the canonical one, \
             or the rewrite never runs"
        );

        // The pattern the operator spelled, and the canonical root the matcher
        // is compared against.
        let written = vec![format!("{}/*", link.display())];
        let canonical = canonical_policy_patterns(&written);
        assert_eq!(
            canonical,
            vec![format!("{}/*", base.join("real").display())]
        );
        let matcher = globset::Glob::new(&canonical[0]).unwrap().compile_matcher();
        assert!(
            matcher.is_match(format!("{}/proj", base.join("real").display())),
            "the rewritten pattern must match the canonical root: {}",
            canonical[0]
        );
        // The spelling the operator wrote matches nothing: this is the
        // failure the rewrite exists to prevent, and it is why the
        // command-line path needs the same rewrite the config path has.
        let spelled = globset::Glob::new(&written[0]).unwrap().compile_matcher();
        assert!(
            !spelled.is_match(format!("{}/proj", base.join("real").display())),
            "premise: the un-canonicalized spelling must not match"
        );
    }

    // Every lane. The escaped spelling and the matching consequences of it are
    // pure string work, so they are asserted where they can be asserted rather
    // than only on the one platform whose canonical spelling prompted it.
    // What this cannot cover is `fs::canonicalize`'s own answer on Windows,
    // which is what the lane test below exists for.
    #[test]
    fn a_spliced_canonical_spelling_matches_the_directory_it_names() {
        let d = tempfile::tempdir().unwrap();
        // Derived from the canonical root for the same macOS reason the Unix
        // test above gives: `tempdir()` and `canonicalize` disagree about the
        // first segment under `/var`. Through `glob_spelling` because on
        // Windows `canonicalize` answers `\\?\C:\…`, and a fixture rooted there
        // would be testing the Win32 prefix rather than the directory name —
        // its `?` is a glob metacharacter, so the pattern split would land
        // inside it. The hosted Windows lane found exactly that.
        let base = PathBuf::from(glob_spelling(&fs::canonicalize(d.path()).unwrap()));
        let real = base.join("real[abc]");
        fs::create_dir_all(&real).unwrap();
        for sibling in ["reala", "realb"] {
            fs::create_dir_all(base.join(sibling)).unwrap();
        }

        // Both halves of the fix, asserted directly. The spelling is what a
        // candidate is compared against on *every* platform, so a `\` left in
        // it is a Windows-only defect: there it cannot match a candidate whose
        // separators have been normalized away, and the escape would have to be
        // the other escape as well.
        let spelling = glob_spelling(&real);
        assert!(
            !spelling.contains('\\'),
            "the spliced spelling must be /-spelled on every platform: {spelling}"
        );
        assert_eq!(
            spelling,
            format!("{}/real[abc]", glob_spelling(&base)),
            "a canonical path spells its own brackets, which is what has to be escaped"
        );
        let spliced = escape_glob_literal(&spelling)
            .expect("a bracketed name is escapable; only `{{` and `}}` are not");
        assert_eq!(spliced, format!("{}/real[[]abc[]]", glob_spelling(&base)));

        let matcher = globset::Glob::new(&format!("{spliced}/*"))
            .unwrap()
            .compile_matcher();
        assert!(
            matcher.is_match(format!("{}/proj", glob_spelling(&real))),
            "the named tree must match the spliced spelling {spliced}"
        );
        for sibling in ["reala", "realb"] {
            assert!(
                !matcher.is_match(format!("{}/{sibling}/proj", glob_spelling(&base))),
                "{sibling} must not match the spliced spelling {spliced}"
            );
        }

        // The premise of everything above is asserted rather than assumed.
        let unescaped = format!("{}/real[abc]/*", glob_spelling(&base));
        let unescaped = globset::Glob::new(&unescaped).unwrap().compile_matcher();
        assert!(
            !unescaped.is_match(format!("{}/proj", glob_spelling(&real))),
            "premise: the unescaped reading must NOT match the directory it names"
        );
        assert!(
            unescaped.is_match(format!("{}/reala/proj", glob_spelling(&base))),
            "premise: the unescaped reading must match a sibling, which is the defect"
        );

        // The same splice with the Windows answer to the platform-dependent
        // questions, asserted on this lane too. A `/`-spelled candidate is what
        // `globset` builds on every platform, so these two matches are the ones
        // a Windows run would make — which is why the rule can be pinned here
        // rather than only on a platform that has a Windows filesystem.
        //
        // The second case is what the hosted lane found: a verbatim
        // `\\?\C:\…` spelling has a `?` in it, which is both a metacharacter
        // and not part of the path. Splicing it as-is yields a pattern that
        // cannot match any candidate a walk produces.
        let windows_spliced =
            escape_glob_literal(&glob_spelling_with(r"C:\Users\runneradmin\real[abc]", '\\'))
                .unwrap();
        assert_eq!(
            windows_spliced, "C:/Users/runneradmin/real[[]abc[]]",
            "a Windows canonical spelling is `/`-spelled and its brackets escaped"
        );
        let windows = globset::Glob::new(&format!("{windows_spliced}/*"))
            .unwrap()
            .compile_matcher();
        assert!(
            windows.is_match("C:/Users/runneradmin/real[abc]/proj"),
            "the spliced Windows spelling must match the tree it names"
        );
        assert!(
            !windows.is_match("C:/Users/runneradmin/reala/proj"),
            "the spliced Windows spelling must not match a sibling"
        );

        // The same input verbatim, which is what `fs::canonicalize` answers on
        // a Windows lane. Stripping the prefix is what keeps the pattern
        // expressible at all: `?` is a metacharacter, so the prefix would
        // otherwise end up escaped into the middle of the pattern and require a
        // candidate no walk produces.
        for (verbatim, expected) in [
            (
                r"\\?\C:\Users\runneradmin\real[abc]",
                "C:/Users/runneradmin/real[abc]",
            ),
            (
                r"\\?\UNC\server\share\real[abc]",
                "//server/share/real[abc]",
            ),
        ] {
            let spelling = glob_spelling_with(verbatim, '\\');
            assert_eq!(
                spelling, expected,
                "a verbatim prefix is a Win32 artefact, not part of the path"
            );
            let spliced = escape_glob_literal(&spelling).unwrap();
            let matcher = globset::Glob::new(&format!("{spliced}/*"))
                .unwrap()
                .compile_matcher();
            assert!(
                matcher.is_match(format!("{expected}/proj")),
                "the de-verbatim spelling must still match the tree it names: {spliced}"
            );
        }

        // The third Windows refusal, asserted on every lane: a prefix ending in
        // `\` is a dangling escape only where `\` escapes. On Windows it is the
        // ordinary trailing separator of `C:\dev\proj\*`, and refusing it refused
        // the whole rewrite for every `\`-spelled pattern on the platform.
        assert!(
            !dangling_trailing_escape(r"C:\Users\runneradmin\proj\", false),
            "a trailing separator is not a dangling escape where `\\` is a separator"
        );
        assert!(
            dangling_trailing_escape("/home/you/proj\\", true),
            "a trailing `\\` is a dangling escape where it escapes"
        );
        assert!(!dangling_trailing_escape("/home/you/proj/", true));
    }

    // Unix, and the mirror of the defect above: a `\` is legal in a Unix file
    // name and is the escape character in a Unix pattern, so it has to be
    // doubled to splice. `escape_glob_literal` used to refuse it outright, which
    // left this prefix un-rewritten — the same no-op, on the other platform.
    #[cfg(unix)]
    #[test]
    fn a_backslash_in_a_canonical_directory_name_is_spliced_as_a_escape() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let real = base.join("back\\slash");
        fs::create_dir_all(&real).unwrap();
        let link = base.join("bslink");
        symlink(&real, &link).unwrap();

        let written = format!("{}/*", link.display());
        let rewritten = canonical_pattern_prefix(&written, PatternKind::Glob);
        assert_eq!(
            rewritten,
            format!("{}/back\\\\slash/*", base.display()),
            "a literal backslash in the canonical name is spliced as an escaped backslash"
        );
        // A splice that compiled to the wrong text would pass the equality
        // above and still match nothing, so the compiled behaviour is asserted
        // too: `\\` is a literal `\`, not an escape of `s`.
        let matcher = globset::Glob::new(&rewritten).unwrap().compile_matcher();
        assert!(
            matcher.is_match(format!("{}/proj", real.display())),
            "the named tree must match {rewritten}"
        );
        assert!(
            !matcher.is_match(format!("{}/backslash/proj", base.display())),
            "an unescaped reading would have matched `backslash`: {rewritten}"
        );
    }

    // Windows. The end-to-end lane that was asked for: a real canonical spelling
    // from `fs::canonicalize`, a real bracket in a real file name, and the
    // production path from a `config.toml` to a compiled matcher.
    //
    // fixture-scope: `#[cfg(windows)]` is the explicit scope. The alias a
    // canonical rewrite needs — two names for one directory — is a symlink on
    // Unix and a junction here; a Windows symlink needs Developer Mode or
    // elevation, which a hosted runner does not grant, so `mklink /J` is the
    // alias that can actually be made there. The junction fails loudly if it
    // cannot be made, because a fixture that quietly did not run is the exact
    // shape this repository has been bitten by before.
    #[cfg(windows)]
    #[test]
    fn a_bracketed_canonical_spelling_is_matched_literally_on_windows() {
        let d = tempfile::tempdir().unwrap();
        // Rooted at the drive-letter spelling, not `canonicalize`'s own answer.
        // On this platform `canonicalize` answers `\\?\C:\…`, and a pattern
        // written from that text splits at the prefix's `?` — which is how the
        // first run of this test on the hosted lane failed, with the rewrite
        // correctly declining a prefix it could not express.
        let base = PathBuf::from(glob_spelling(&fs::canonicalize(d.path()).unwrap()));
        assert!(
            !base.display().to_string().contains('?'),
            "premise: the fixture root must be spelled the way a user spells it"
        );
        let real = base.join("real[abc]");
        fs::create_dir_all(&real).unwrap();
        for sibling in ["reala", "realb"] {
            fs::create_dir_all(base.join(sibling)).unwrap();
        }
        let link = base.join("link");
        // Backslashes, not the `/` this fixture's paths are built from: `cmd`
        // reads a `/` as a switch introducer, so `C:/Users/…` reaches `mklink`
        // as `Invalid switch - "Users"`. The hosted lane said so first.
        let link_arg = link.display().to_string().replace('/', "\\");
        let real_arg = real.display().to_string().replace('/', "\\");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link_arg)
            .arg(&real_arg)
            .output()
            .unwrap();
        assert!(
            made.status.success(),
            "fixture-scope: a directory junction is the Windows alias a canonical \
             rewrite needs, and it needs no elevation: {}",
            String::from_utf8_lossy(&made.stderr)
        );
        assert_ne!(
            link.display().to_string(),
            real.display().to_string(),
            "premise: the fixture needs a spelling that is not the canonical one"
        );

        // The pattern is written the way a Windows user writes one, in `\` and
        // all. globset compiles a `\` in a pattern to `/` on this platform, so
        // the user's own spelling is not part of the defect.
        let written = format!("{link_arg}\\*");
        let config = base.join("config.toml");
        fs::write(
            &config,
            format!("[cleanup.policy]\nexclude = [{}]\n", toml_string(&written)),
        )
        .unwrap();
        let exclude = load(&config).unwrap().cleanup.policy.exclude;
        assert_eq!(exclude.len(), 1);
        // The canonical spelling, escaped and `/`-spelled, with the user's own
        // separator run and glob tail spliced back on verbatim.
        assert_eq!(
            exclude[0],
            format!("{}/real[[]abc[]]\\*", glob_spelling(&base)),
            "the rewritten pattern is the canonical name, escaped, with the \
             user's own separators and tail untouched"
        );

        let matcher = globset::Glob::new(&exclude[0]).unwrap().compile_matcher();
        assert!(
            matcher.is_match(format!("{}/proj", glob_spelling(&real))),
            "the named tree must match the spliced spelling {}",
            exclude[0]
        );
        for sibling in ["reala", "realb"] {
            assert!(
                !matcher.is_match(format!("{}/{sibling}/proj", glob_spelling(&base))),
                "{sibling} must not match the spliced spelling {}",
                exclude[0]
            );
        }

        // The premise again, on this platform: the shipped spelling misses
        // the tree the user named and matches a sibling they never wrote down.
        let unescaped = format!("{}/real[abc]/*", glob_spelling(&base));
        let unescaped = globset::Glob::new(&unescaped).unwrap().compile_matcher();
        assert!(!unescaped.is_match(format!("{}/proj", glob_spelling(&real))));
        assert!(unescaped.is_match(format!("{}/reala/proj", glob_spelling(&base))));
    }

    #[test]
    fn windows_drive_roots_are_recognised_as_absolute_prefixes() {
        // `C:\` trims to `C:`, which `Path::is_absolute` reports as
        // drive-relative. The canonicalizer must still treat it as a root
        // (already canonical, kept as-is) rather than refusing the rewrite on
        // exactly the platform it matters for. Portable: pure string logic.
        assert!(is_windows_drive_root("C:"));
        assert!(is_windows_drive_root("d:"));
        assert!(!is_windows_drive_root("C:\\proj"));
        assert!(!is_windows_drive_root("CC:"));
        assert!(!is_windows_drive_root("C"));
        assert!(!is_windows_drive_root(""));
        assert!(!is_windows_drive_root("/tmp"));
        // A drive-rooted pattern keeps its spelling (the root is canonical).
        assert_eq!(
            canonical_pattern_prefix("C:\\*", PatternKind::Glob),
            "C:\\*"
        );
    }
    #[test]
    fn recency_seconds_of_zero_is_rejected() {
        // 0 silently disables the inactivity guard. The default is 300, so an
        // explicit 0 is always a mistake and must be reported as one.
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        fs::write(&p, "[scan]\nrecency_seconds = 0\n").unwrap();
        let err = load(&p).unwrap_err().to_string();
        assert!(err.contains("recency_seconds"), "{err}");
        assert!(err.contains("inactivity guard"), "{err}");
        fs::write(&p, "[scan]\nrecency_seconds = 1\n").unwrap();
        assert_eq!(load(&p).unwrap().scan.recency_seconds, 1);
    }

    #[test]
    fn out_of_range_retention_reports_a_range_not_a_parse_error() {
        // A value beyond the field's integer width surfaces as a TOML parse
        // error ("invalid type: integer, expected u16").
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        fs::write(&p, "[scan]\nlearned_root_retention_days = 99999\n").unwrap();
        let err = load(&p).unwrap_err().to_string();
        assert!(
            err.contains("learned_root_retention_days must be between 0 and 3650"),
            "{err}"
        );
        fs::write(&p, "[scan]\nlearned_root_retention_days = 7\n").unwrap();
        assert_eq!(load(&p).unwrap().scan.learned_root_retention_days, 7);
    }

    #[test]
    fn invalid_scan_ignore_glob_is_reported_at_load() {
        // An invalid `scan.ignore` glob must be reported, not silently
        // ignored until it fails later (or never).
        //
        // The pattern must be absolute on *this* platform, otherwise the
        // absolute-path check fires first and the test would pass/fail for a
        // reason unrelated to glob compilation. Derive it from the platform
        // temporary directory instead of hardcoding a POSIX literal.
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        let absolute_invalid = d.path().join("[unclosed");
        let pattern = absolute_invalid.to_string_lossy().replace('\\', "/");
        fs::write(&p, format!("[scan]\nignore = [\"{pattern}\"]\n")).unwrap();
        let err = load(&p).unwrap_err().to_string();
        assert!(err.contains("invalid scan.ignore glob"), "{err}");
    }

    #[test]
    fn default_recency_and_absent_config() {
        let d = tempfile::tempdir().unwrap();
        let c = load(&d.path().join("missing.toml")).unwrap();
        assert_eq!(c.scan.recency_seconds, 300);
    }
    #[test]
    fn malformed_and_relative_paths_fail() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("bad.toml");
        fs::write(&p, "[scan]\nrecency_seconds = nope\n").unwrap();
        assert!(load(&p).is_err());
        fs::write(&p, "[scan]\nroot = \"relative\"\n").unwrap();
        assert!(load(&p).is_err());
        fs::write(
            &p,
            "[cleanup]\nallowed_output_roots = [\"relative/root\"]\n",
        )
        .unwrap();
        assert!(load(&p).is_err());
    }
    #[test]
    fn checked_in_template_parses_and_matches_defaults() {
        let config: Config =
            toml::from_str(CONFIG_TEMPLATE).expect("checked-in template must parse");
        assert_eq!(config.scan.recency_seconds, 300);
        assert!(config.scan.root.is_none());
        assert!(config.scan.ignore.is_empty());
        assert!(config.scan.unignore.is_empty());
        assert!(config.cleanup.allowed_output_roots.is_empty());
        let defaults = Config::default();
        assert_eq!(config.scan.recency_seconds, defaults.scan.recency_seconds);
        assert_eq!(config.scan.root, defaults.scan.root);
        assert_eq!(config.scan.ignore, defaults.scan.ignore);
        assert_eq!(config.scan.unignore, defaults.scan.unignore);
        assert_eq!(
            config.cleanup.allowed_output_roots,
            defaults.cleanup.allowed_output_roots
        );
    }
    #[test]
    fn config_template_matches_repository_file() {
        let on_disk = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/config.toml"))
            .expect("repository config.toml must exist");
        assert_eq!(
            CONFIG_TEMPLATE, on_disk,
            "bootstrap source must equal the checked-in template"
        );
    }
    #[test]
    fn legacy_cleanup_config_loads_with_neutral_policy() {
        let config: Config = toml::from_str("[cleanup]\nallowed_output_roots = []\n").unwrap();
        assert_eq!(config.cleanup.policy.min_reclaimable_bytes, 0);
        assert_eq!(config.cleanup.policy.min_inactive_seconds, None);
        assert!(config.cleanup.policy.include.is_empty());
        assert!(config.cleanup.policy.exclude.is_empty());
    }
    #[test]
    fn cleanup_policy_globs_and_durations_are_validated() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("config.toml");
        fs::write(&path, "[cleanup.policy]\ninclude = [\"[\"]\n").unwrap();
        assert!(load(&path).is_err());
        fs::write(
            &path,
            "[cleanup.policy]\nmin_inactive_seconds = 18446744073709551615\n",
        )
        .unwrap();
        assert!(load(&path).is_err());
    }
    #[test]
    fn operational_bootstrap_refuses_overwrite() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        let initial = load_or_create(&p).unwrap();
        assert_eq!(initial.scan.recency_seconds, 300);
        fs::write(&p, "[scan]\nrecency_seconds = 61\n").unwrap();
        assert_eq!(load_or_create(&p).unwrap().scan.recency_seconds, 61);
    }
    #[test]
    fn bootstrap_bytes_equal_checked_in_template() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        load_or_create(&p).unwrap();
        let written = fs::read_to_string(&p).unwrap();
        assert_eq!(written, CONFIG_TEMPLATE);
        // The written file must load and match defaults.
        let loaded = load(&p).unwrap();
        assert_eq!(loaded.scan.recency_seconds, 300);
    }
    #[test]
    fn malformed_config_is_not_replaced_automatically() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        fs::write(&p, "[scan]\nrecency_seconds = nope\n").unwrap();
        assert!(load(&p).is_err());
        assert!(load_or_create(&p).is_err());
        assert_eq!(
            fs::read_to_string(&p).unwrap(),
            "[scan]\nrecency_seconds = nope\n"
        );
    }
    #[test]
    fn concurrent_first_use_creates_one_complete_template() {
        // The premise has to be *likely*, not merely possible. A single
        // 8-thread round against one directory hit the race roughly one run in
        // three on Windows, which is not a premise a guard can rest on: the
        // defect it guards is invisible on the runs that pass. Repeated rounds
        // against a fresh nested directory each time give every losing thread
        // many more chances to observe the destination while it is being
        // created, on every platform.
        const WORKERS: usize = 16;
        const ROUNDS: usize = 24;
        let d = tempfile::tempdir().unwrap();
        for round in 0..ROUNDS {
            let p = d.path().join(format!("round{round}/config.toml"));
            let workers: Vec<_> = (0..WORKERS)
                .map(|_| {
                    let path = p.clone();
                    std::thread::spawn(move || load_or_create(&path).unwrap())
                })
                .collect();
            for worker in workers {
                assert_eq!(
                    worker.join().unwrap().scan.recency_seconds,
                    300,
                    "round {round}: every racer must succeed"
                );
            }
            assert_eq!(
                fs::read(&p).unwrap(),
                CONFIG_TEMPLATE.as_bytes(),
                "round {round}: one complete template, never a partial one"
            );
        }
    }

    /// Make `link`/`linkat` report `ENOSYS` on the calling thread.
    ///
    /// `create_initial` publishes by hard-linking a fully written staging file,
    /// and falls back to `create_new` when `link(2)` says the filesystem has no
    /// hard links. Nothing else in the process can produce that condition, and
    /// no filesystem a test can reach does either — see
    /// `the_config_is_published_on_a_filesystem_without_hard_links`.
    ///
    /// A seccomp filter is the one thing that can: it changes what the real
    /// syscall returns, on the real thread, with no seam in production code.
    ///
    /// The filter is per-thread and cannot be removed once installed, so this
    /// must run on a thread that is about to exit.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    mod hard_link_trap {
        // Declared here rather than taken from a crate: `cargo-cleanme` has no
        // `libc` dependency and a test-only FFI shim is not a reason to add
        // one. `sock_filter`/`sock_fprog` are the kernel's own layouts.
        #[repr(C)]
        struct SockFilter {
            code: u16,
            jt: u8,
            jf: u8,
            k: u32,
        }
        #[repr(C)]
        struct SockFprog {
            len: u16,
            filter: *const SockFilter,
        }

        const LD_W_ABS: u16 = 0x20;
        const JEQ_K: u16 = 0x15;
        const RET_K: u16 = 0x06;
        const AUDIT_ARCH_X86_64: u32 = 0xc000_003e;
        const RET_ALLOW: u32 = 0x7fff_0000;
        const RET_ERRNO: u32 = 0x0005_0000;
        const ENOSYS: u32 = 38;
        const SYS_LINK: u32 = 86;
        const SYS_LINKAT: u32 = 265;
        const PR_SET_NO_NEW_PRIVS: i32 = 38;
        const PR_SET_SECCOMP: i32 = 22;
        const SECCOMP_MODE_FILTER: i32 = 2;

        unsafe extern "C" {
            fn prctl(option: i32, ...) -> i32;
        }

        pub fn install() {
            // `seccomp_data` is {nr, arch, instruction_pointer, args[6]}, so the
            // syscall number is the first word and the architecture the second.
            // Both `link(2)` and the `linkat(2)` glibc actually calls are
            // trapped: the number differs per architecture, so this test is
            // x86_64-only rather than wrong on the others.
            let program = [
                SockFilter {
                    code: LD_W_ABS,
                    jt: 0,
                    jf: 0,
                    k: 4,
                },
                SockFilter {
                    code: JEQ_K,
                    jt: 1,
                    jf: 0,
                    k: AUDIT_ARCH_X86_64,
                },
                // A match continues below; a foreign architecture is allowed
                // through, because a filter that wedged the process would be
                // worse than no filter at all.
                SockFilter {
                    code: RET_K,
                    jt: 0,
                    jf: 0,
                    k: RET_ALLOW,
                },
                SockFilter {
                    code: LD_W_ABS,
                    jt: 0,
                    jf: 0,
                    k: 0,
                },
                SockFilter {
                    code: JEQ_K,
                    jt: 2,
                    jf: 0,
                    k: SYS_LINKAT,
                },
                SockFilter {
                    code: JEQ_K,
                    jt: 1,
                    jf: 0,
                    k: SYS_LINK,
                },
                SockFilter {
                    code: RET_K,
                    jt: 0,
                    jf: 0,
                    k: RET_ALLOW,
                },
                SockFilter {
                    code: RET_K,
                    jt: 0,
                    jf: 0,
                    k: RET_ERRNO | ENOSYS,
                },
            ];
            let prog = SockFprog {
                len: program.len() as u16,
                filter: program.as_ptr(),
            };
            // SAFETY: both calls pass an integer and, for the second, a pointer
            // to `prog`, which outlives the call. The kernel copies the program
            // before returning.
            unsafe {
                // Without `NO_NEW_PRIVS` a filter needs CAP_SYS_ADMIN, and this
                // must not require privilege to run.
                assert_eq!(
                    prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0),
                    0,
                    "could not set NO_NEW_PRIVS: errno {}",
                    std::io::Error::last_os_error()
                );
                assert_eq!(
                    prctl(
                        PR_SET_SECCOMP,
                        SECCOMP_MODE_FILTER,
                        &prog as *const SockFprog
                    ),
                    0,
                    "could not install the link trap: errno {}",
                    std::io::Error::last_os_error()
                );
            }
        }
    }

    /// The no-hard-links filesystem the `create_new` fallback exists for.
    ///
    /// `create_initial` publishes with `hard_link`, and takes a `create_new`
    /// fallback when the filesystem reports hard links are unsupported — FAT32
    /// and exFAT, several CIFS mounts, WSL's `/mnt/c` drvfs. Before the
    /// fallback every command on such a filesystem failed at startup, because
    /// `load_or_create` is on every path.
    ///
    /// The condition cannot be staged with a fixture. No writable filesystem in
    /// a test runner lacks hard links, and the Linux kernel does not report
    /// that capability as "unsupported" in the first place: a filesystem with
    /// no `link` method gives `EPERM`, a read-only one `EROFS`, and a
    /// cross-device link `EXDEV` — `PermissionDenied`, `Other` and
    /// `CrossesDevices`, never `ErrorKind::Unsupported`. The only errno the
    /// branch tests for is the one a seccomp filter can produce, so the fixture
    /// traps `link(2)` on a thread of its own (see `hard_link_trap`).
    ///
    /// Two claims, and the first is what the fallback *is*: on such a
    /// filesystem the config must still be published, completely.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn the_config_is_published_on_a_filesystem_without_hard_links() {
        let d = tempfile::tempdir().unwrap();
        let fresh = d.path().join("fresh/config.toml");
        let raced = d.path().join("raced/config.toml");
        // A racer's complete config, published a moment earlier.
        let winner = b"# a concurrent winner\nrecency_seconds = 300\n";
        fs::create_dir_all(raced.parent().unwrap()).unwrap();
        fs::write(&raced, winner).unwrap();
        let probe_src = d.path().join("probe");
        let probe_dst = d.path().join("probe.link");
        fs::write(&probe_src, b"probe").unwrap();

        let (published, raced_result) = std::thread::spawn({
            let probe_src = probe_src.clone();
            let probe_dst = probe_dst.clone();
            let raced = raced.clone();
            let fresh = fresh.clone();
            move || {
                hard_link_trap::install();
                // The premise, checked on this thread and not assumed: if the
                // trap missed the syscall `std` used, `hard_link` would succeed
                // and everything below would be testing the primary path.
                let trapped = std::fs::hard_link(&probe_src, &probe_dst).unwrap_err();
                assert_eq!(
                    trapped.kind(),
                    std::io::ErrorKind::Unsupported,
                    "premise: link(2) must report the capability as unsupported, got {trapped}"
                );
                (create_initial(&fresh), create_initial(&raced))
            }
        })
        .join()
        .expect("the trapped thread panicked");

        // Without the fallback this is an `AppError::Io` and no config at all,
        // which is the startup failure the fallback removed.
        published.unwrap_or_else(|e| panic!("publication must survive the fallback: {e}"));
        assert_eq!(
            fs::read(&fresh).unwrap(),
            CONFIG_TEMPLATE.as_bytes(),
            "the fallback must write the whole template, not a prefix of it"
        );

        // The exclusivity the design cannot give up: a loser must not touch a
        // winner's config. `create_new` is what guarantees it — `create(true)`
        // would truncate these bytes and report success.
        raced_result.unwrap_or_else(|e| panic!("a lost race is success, not failure: {e}"));
        assert_eq!(
            fs::read(&raced).unwrap(),
            winner,
            "the fallback must not overwrite a config another process published"
        );
        let _ = fs::remove_file(&probe_src);
    }

    #[test]
    fn staging_cleanup_warning_escapes_path_and_error() {
        let path = Path::new("/tmp/\u{1b}bad\u{202e}.tmp");
        let error = std::io::Error::other("failure\nsecond line");
        let warning = staging_cleanup_warning(path, &error);
        assert!(
            warning.starts_with("cargo-cleanme: could not remove staging file "),
            "the warning keeps its human prefix: {warning:?}"
        );
        assert!(warning.contains("\\u{1b}"), "{warning:?}");
        assert!(warning.contains("\\u{202e}"), "{warning:?}");
        assert!(warning.contains("\\u{a}"), "{warning:?}");
        assert!(!warning.contains('\u{1b}'), "{warning:?}");
        assert!(!warning.contains('\u{202e}'), "{warning:?}");
        assert_eq!(warning.lines().count(), 1, "{warning:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_literal_unignore_with_brackets_is_canonicalized_as_a_whole_path() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let real = base.join("real/proj[1]");
        fs::create_dir_all(&real).unwrap();
        let link = base.join("link");
        symlink(base.join("real"), &link).unwrap();
        assert_ne!(
            link.display().to_string(),
            base.join("real").display().to_string(),
            "the fixture needs a spelling that is not the canonical one"
        );

        let config = base.join("config.toml");
        let spelled = link.join("proj[1]");
        fs::write(
            &config,
            format!(
                "[scan]\nunignore = [{}]\n",
                toml_string(&spelled.display().to_string())
            ),
        )
        .unwrap();
        let loaded = load(&config).unwrap();
        assert_eq!(
            loaded.scan.unignore,
            vec![real],
            "the whole literal path must be canonicalized, bracket included"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_literal_unignore_ending_in_backslash_is_canonicalized() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let name = format!("proj{}", '\\');
        let real = base.join("real").join(&name);
        fs::create_dir_all(&real).unwrap();
        let link = base.join("link");
        symlink(base.join("real"), &link).unwrap();
        assert_ne!(
            link.display().to_string(),
            base.join("real").display().to_string(),
            "the fixture needs a spelling that is not the canonical one"
        );

        let config = base.join("config.toml");
        let spelled = link.join(&name);
        fs::write(
            &config,
            format!(
                "[scan]\nunignore = [{}]\n",
                toml_string(&spelled.display().to_string())
            ),
        )
        .unwrap();
        let loaded = load(&config).unwrap();
        assert_eq!(
            loaded.scan.unignore,
            vec![real],
            "a literal path ending in a backslash must be canonicalized as a whole"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_config_symlink_is_reported_instead_of_treated_as_absent() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let config = d.path().join("config.toml");
        symlink(d.path().join("missing.toml"), &config).unwrap();

        match load(&config) {
            Err(AppError::Config(message)) => {
                assert!(message.contains("dangling symlink"), "{message}");
                assert!(message.contains("config.toml"), "{message}");
            }
            other => panic!("load must reject a dangling config symlink, got {other:?}"),
        }
        for error in [
            load_or_create(&config).unwrap_err(),
            ensure_exists(&config).unwrap_err(),
        ] {
            assert!(
                error.to_string().contains("dangling symlink"),
                "the error must name the dangling symlink: {error}"
            );
        }
        assert!(
            fs::symlink_metadata(&config)
                .unwrap()
                .file_type()
                .is_symlink(),
            "the dangling symlink must not be replaced"
        );
    }
}
