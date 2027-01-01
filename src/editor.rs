use std::{
    env,
    path::{Path, PathBuf},
};

/// Resolve VISUAL, EDITOR, or the deterministic fallback without invoking a shell.
pub fn resolve_editor() -> Result<(PathBuf, Vec<String>), String> {
    for key in ["VISUAL", "EDITOR"] {
        if let Ok(value) = env::var(key)
            && !value.trim().is_empty()
        {
            let mut words = match split_words(&value) {
                Ok(words) => words,
                Err(_) => continue,
            };
            if words.is_empty() {
                continue;
            }
            // An unusable value in one variable must not hide the next
            // candidate: fall through to EDITOR, then to the fallback list.
            let program = words[0].clone();
            if let Some(resolved) = resolve_program(&program) {
                words.remove(0);
                return Ok((resolved, words));
            }
        }
    }
    for name in ["hx", "vim", "vi", "nano"] {
        if let Some(program) = find_on_path(name) {
            return Ok((program, Vec::new()));
        }
    }
    Err(
        "no editor found; set VISUAL or EDITOR to an executable, or install hx, vim, vi, or nano"
            .into(),
    )
}

fn resolve_program(spec: &str) -> Option<PathBuf> {
    let path = Path::new(spec);
    if path.components().count() > 1 || path.is_absolute() {
        // Explicit paths must be runnable, not merely present; otherwise a
        // known launch failure would hide the next candidate.
        #[cfg(windows)]
        {
            let pathext = pathext_suffixes(env::var_os("PATHEXT").as_deref());
            for candidate in windows_candidate_names(spec, &pathext) {
                let candidate = PathBuf::from(candidate);
                if windows_runnable_file(&candidate, &pathext) {
                    return Some(candidate);
                }
            }
            return None;
        }
        #[cfg(not(windows))]
        {
            return runnable_file(path).then(|| path.to_path_buf());
        }
    }
    find_on_path(spec)
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let paths = env::var_os("PATH")?;
    for dir in env::split_paths(&paths) {
        #[cfg(windows)]
        {
            let pathext = pathext_suffixes(env::var_os("PATHEXT").as_deref());
            for candidate in windows_candidate_names(name, &pathext) {
                let p = dir.join(candidate);
                if windows_runnable_file(&p, &pathext) {
                    return Some(p);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let p = dir.join(name);
            if runnable_file(&p) {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(unix)]
unsafe extern "C" {
    fn geteuid() -> u32;
    fn getegid() -> u32;
}

fn runnable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = path.metadata() else {
            return false;
        };
        if !meta.is_file() {
            return false;
        }
        let mode = meta.mode();
        // SAFETY: geteuid and getegid take no arguments and are always
        // available in POSIX libc; they cannot fail.
        let (euid, egid) = unsafe { (geteuid(), getegid()) };
        // Effective permission, not "some execute bit exists": a file the
        // current user cannot execute would fail at launch instead of falling
        // through to the next candidate. Supplementary groups are not
        // consulted and are treated as other, a conservative false negative.
        if meta.uid() == euid {
            mode & 0o100 != 0
        } else if meta.gid() == egid {
            mode & 0o010 != 0
        } else {
            mode & 0o001 != 0
        }
    }
    #[cfg(not(unix))]
    {
        #[cfg(windows)]
        {
            windows_runnable_file(path, &pathext_suffixes(env::var_os("PATHEXT").as_deref()))
        }
        #[cfg(not(windows))]
        {
            path.is_file()
        }
    }
}

/// Default Windows executable extensions when `PATHEXT` is unset or empty.
#[cfg(any(windows, test))]
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";

/// Parse a Windows `PATHEXT` value into its non-empty suffixes.
#[cfg(any(windows, test))]
fn pathext_suffixes(raw: Option<&std::ffi::OsStr>) -> Vec<String> {
    let list: Vec<String> = raw
        .map(|value| {
            value
                .to_string_lossy()
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if list.is_empty() {
        DEFAULT_PATHEXT
            .split(';')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        list
    }
}

/// Candidate file names for a Windows program name.
///
/// A name with no extension is only tried with the `PATHEXT` suffixes — never
/// bare, so an extensionless non-executable file cannot shadow `vim.exe`. A
/// name that already carries an extension is tried as spelled.
#[cfg(any(windows, test))]
fn windows_candidate_names(name: &str, pathext: &[String]) -> Vec<String> {
    if Path::new(name).extension().is_some() {
        return vec![name.to_owned()];
    }
    pathext
        .iter()
        .map(|suffix| format!("{name}{suffix}"))
        .collect()
}

/// True when a Windows path is a regular file whose extension is runnable.
#[cfg(any(windows, test))]
fn windows_runnable_file(path: &Path, pathext: &[String]) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    pathext.iter().any(|suffix| {
        let suffix = suffix.strip_prefix('.').unwrap_or(suffix.as_str());
        !suffix.is_empty() && extension.eq_ignore_ascii_case(suffix)
    })
}

fn split_words(spec: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    let mut chars = spec.chars().peekable();
    while let Some(ch) = chars.next() {
        // Inside a quoted run only the opening quote closes it, and only a
        // double-quoted run honours backslash escapes.
        if let Some(open) = quote {
            match ch {
                c if c == open => quote = None,
                '\\' if open == '"' && matches!(chars.peek(), Some('"' | '\\')) => {
                    word.push(chars.next().unwrap())
                }
                c => word.push(c),
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                started = true;
            }
            '\\' => {
                if let Some(next) = chars.next() {
                    if next.is_whitespace() || next == '\\' || next == '\'' || next == '"' {
                        word.push(next)
                    } else {
                        word.push('\\');
                        word.push(next)
                    }
                } else {
                    return Err("VISUAL/EDITOR has an unfinished escape".into());
                }
                started = true;
            }
            c if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            c => {
                word.push(c);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err("VISUAL/EDITOR has an unfinished quote".into());
    }
    if started {
        words.push(word)
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn parser_preserves_arguments_and_windows_backslashes() {
        assert_eq!(
            split_words("code --wait 'path with spaces'").unwrap(),
            ["code", "--wait", "path with spaces"]
        );
        assert_eq!(
            split_words(r#"editor "C:\Users\Jane\file.toml""#).unwrap(),
            ["editor", r"C:\Users\Jane\file.toml"]
        );
        assert!(split_words("vim 'unfinished").is_err());
    }

    /// An unusable `VISUAL` falls through to usable `EDITOR`; child-process
    /// isolation avoids racing reads of these process-global variables.
    #[test]
    fn unresolvable_visual_falls_through_to_the_next_candidate() {
        let out = crate::progress::test_env::run_in_child(
            "EDITOR_ENV_PROBE_ARMED",
            "editor::tests::unresolvable_visual_probe",
        );
        crate::progress::test_env::assert_probe_ran(&out);
    }

    /// Child-process probe: without its arming marker it leaves the shared
    /// environment untouched; when armed it asserts `VISUAL`/`EDITOR` fallback.
    #[test]
    fn unresolvable_visual_probe() {
        if std::env::var("EDITOR_ENV_PROBE_ARMED").is_err() {
            return;
        }
        let program = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        let editor_name = "ed.exe";
        #[cfg(not(windows))]
        let editor_name = "ed";
        let editor = program.path().join(editor_name);
        // fixture-scope: never spawned on any platform — `resolve_editor` only
        // resolves a program, so the `#!` line is not an executability claim.
        fs::write(&editor, "#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let dir = program.path();
        // SAFETY: this process runs exactly this one test, so no other
        // thread can observe the mutation.
        unsafe {
            std::env::set_var("VISUAL", "/nonexistent/editor");
            std::env::set_var("EDITOR", &editor);
        }
        let (resolved, args) = resolve_editor().unwrap();
        assert_eq!(resolved, editor, "must fall through to EDITOR");
        assert!(args.is_empty());
        unsafe { std::env::remove_var("VISUAL") };
        let (resolved, _) = resolve_editor().unwrap();
        assert_eq!(resolved, editor);
        let _ = dir;
    }

    /// A `VISUAL` that cannot be executed falls through to `EDITOR`.
    ///
    /// The contract at the top of this file says an unusable value in one
    /// variable must not hide the next candidate. A file that is present but
    /// not executable is unusable: accepting it produced a launch that failed
    /// with "Permission denied", while the resolver had already decided the
    /// value was good and never consulted `EDITOR` or the fallback list.
    ///
    /// Platform scope: the executable-bit check is Unix-only; on Windows the
    /// analogous rule is the `PATHEXT` extension filter (a file whose
    /// extension is not in `PATHEXT`, or which has no extension, is not a
    /// runnable candidate).
    #[cfg(unix)]
    #[test]
    fn an_unexecutable_visual_falls_through_to_the_next_candidate() {
        let out = crate::progress::test_env::run_in_child(
            "EDITOR_ENV_PROBE_ARMED",
            "editor::tests::unexecutable_visual_probe",
        );
        crate::progress::test_env::assert_probe_ran(&out);
    }

    #[test]
    fn windows_candidates_use_pathext_and_never_a_bare_extensionless_name() {
        let pathext = pathext_suffixes(None);
        assert_eq!(pathext, [".COM", ".EXE", ".BAT", ".CMD"]);
        let candidates = windows_candidate_names("vim", &pathext);
        assert_eq!(
            candidates,
            ["vim.COM", "vim.EXE", "vim.BAT", "vim.CMD"],
            "an extensionless file must never shadow a PATHEXT entry"
        );
        assert!(!candidates.iter().any(|c| c == "vim"));
        assert_eq!(
            windows_candidate_names("code.cmd", &pathext),
            ["code.cmd"],
            "a name that already has an extension is tried as spelled"
        );
        let custom = pathext_suffixes(Some(std::ffi::OsStr::new(".EXE;.CMD;")));
        assert_eq!(custom, [".EXE", ".CMD"]);
        assert_eq!(pathext_suffixes(Some(std::ffi::OsStr::new(""))), pathext);
    }

    #[test]
    fn windows_runnable_file_requires_a_pathext_extension() {
        let dir = tempfile::tempdir().unwrap();
        let pathext = pathext_suffixes(None);
        for (name, expected) in [
            ("ed.exe", true),
            ("ed.EXE", true),
            ("ed.Cmd", true),
            ("ed", false),
            ("ed.txt", false),
            ("ed.exe.bak", false),
        ] {
            let path = dir.path().join(name);
            fs::write(&path, b"not executed").unwrap();
            assert_eq!(windows_runnable_file(&path, &pathext), expected, "{name}");
        }
        assert!(
            !windows_runnable_file(&dir.path().join("missing.exe"), &pathext),
            "a missing file is not runnable"
        );
    }

    /// Armed child-process probe; direct tests leave shared environment alone.
    #[cfg(unix)]
    #[test]
    fn unexecutable_visual_probe() {
        if std::env::var("EDITOR_ENV_PROBE_ARMED").is_err() {
            return;
        }
        let program = tempfile::tempdir().unwrap();
        // Present, readable, and not executable: a value the resolver must
        // reject rather than resolve.
        let unusable = program.path().join("not-executable");
        fs::write(&unusable, "#!/bin/sh\nexit 0\n").unwrap();
        let editor = program.path().join("ed");
        fs::write(&editor, "#!/bin/sh\nexit 0\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&editor, fs::Permissions::from_mode(0o755)).unwrap();
        }
        // SAFETY: this process runs exactly this one test, so no other
        // thread can observe the mutation.
        unsafe {
            std::env::set_var("VISUAL", &unusable);
            std::env::set_var("EDITOR", &editor);
        }
        let (resolved, args) = resolve_editor().unwrap();
        assert_eq!(
            resolved, editor,
            "a VISUAL that cannot be executed must not hide EDITOR"
        );
        assert!(args.is_empty());

        // Owner cannot execute this file even though an other-execute bit is
        // set. Accepting it would fail with EACCES instead of falling through.
        let other_only = program.path().join("other-only");
        fs::write(&other_only, "#!/bin/sh\nexit 0\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&other_only, fs::Permissions::from_mode(0o001)).unwrap();
        }
        // SAFETY: this process runs exactly this one test.
        unsafe {
            std::env::set_var("VISUAL", &other_only);
        }
        let (resolved, args) = resolve_editor().unwrap();
        assert_eq!(
            resolved, editor,
            "an owner-execute-less VISUAL must not hide EDITOR"
        );
        assert!(args.is_empty());
        unsafe {
            std::env::remove_var("VISUAL");
            std::env::remove_var("EDITOR");
        }
    }

    #[cfg(unix)]
    #[test]
    fn runnable_file_requires_the_effective_users_execute_bit() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let executable = dir.path().join("owner-executable");
        fs::write(&executable, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(runnable_file(&executable), "owner execute bit is runnable");
        let other_only = dir.path().join("other-executable");
        fs::write(&other_only, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&other_only, fs::Permissions::from_mode(0o001)).unwrap();
        assert!(
            !runnable_file(&other_only),
            "the owner cannot execute a file whose only execute bit belongs to other"
        );
        let no_execute = dir.path().join("not-executable");
        fs::write(&no_execute, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&no_execute, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!runnable_file(&no_execute));
    }
}
