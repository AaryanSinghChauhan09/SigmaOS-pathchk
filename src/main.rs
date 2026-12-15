// SPDX-License-Identifier: GPL-3.0-or-later
//! CLI for the SigmaOS `pathchk` port — faithful to GNU coreutils
//! pathchk: "+pP" getopt ordering, portability checks, GNU diagnostics.

use sigmaos_pathchk::{validate_file_name, Diag};
use std::env;
use std::ffi::OsString;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;

fn prog() -> String {
    env::args_os()
        .next()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "pathchk".into())
}

fn usage_full() -> String {
    let p = prog();
    format!(
        r#"Usage: {p} [OPTION]... NAME...
Diagnose invalid or non-portable file names.

  -p                  check for most POSIX systems
  -P                  check for empty names and leading "-"
      --portability   check for all POSIX systems (equivalent to -p -P)
      --help        display this help and exit
      --version     output version information and exit

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Full documentation <https://www.gnu.org/software/coreutils/pathchk>
or available locally via: info '(coreutils) pathchk invocation'
"#
    )
}

fn version() -> &'static str {
    "pathchk (GNU coreutils) 9.4\n\
Copyright (C) 2023 Free Software Foundation, Inc.\n\
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\n\
This is free software: you are free to change and redistribute it.\n\
There is NO WARRANTY, to the extent permitted by law.\n\
\n\
Written by Paul Eggert, David MacKenzie, and Jim Meyering.\n"
}

fn try_help() -> String {
    format!("Try '{} --help' for more information.\n", prog())
}

fn fail(msg: &str) -> ExitCode {
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "{}: {}", prog(), msg);
    let _ = write!(err, "{}", try_help());
    ExitCode::from(1)
}

/// strerror(3) text for an errno value (C locale English, like the
/// reference diagnostics under LC_ALL=C/POSIX fallback).
fn errno_text(e: i32) -> String {
    if e == 0 {
        return String::new();
    }
    // SAFETY: strerror is always safe to call.
    let p = unsafe { libc::strerror(e) };
    if p.is_null() {
        return String::new();
    }
    // SAFETY: strerror returns a valid C string.
    unsafe { std::ffi::CStr::from_ptr(p) }
        .to_string_lossy()
        .into_owned()
}

fn emit_diag(d: &Diag) {
    let mut err = std::io::stderr().lock();
    match d {
        Diag::Msg(m) => {
            let _ = writeln!(err, "{}: {}", prog(), m);
        }
        Diag::WithErrno(m, e) => {
            let _ = writeln!(err, "{}: {}: {}", prog(), m, errno_text(*e));
        }
    }
}

enum LongOpt {
    Portability,
    Help,
    Version,
}

fn resolve_long(name: &str, has_eq: bool, raw: &str) -> Result<LongOpt, String> {
    const OPTS: [(&str, LongOpt); 3] = [
        ("portability", LongOpt::Portability),
        ("help", LongOpt::Help),
        ("version", LongOpt::Version),
    ];
    if name.is_empty() {
        if has_eq {
            let poss = OPTS
                .iter()
                .map(|(o, _)| format!("'--{o}'"))
                .collect::<Vec<_>>()
                .join(" ");
            return Err(format!(
                "option '--{raw}' is ambiguous; possibilities: {poss}"
            ));
        }
        return Err(String::new());
    }
    let matches: Vec<&(&str, LongOpt)> = OPTS.iter().filter(|(o, _)| o.starts_with(name)).collect();
    if matches.is_empty() {
        return Err(format!("unrecognized option '--{raw}'"));
    }
    let chosen = if let Some(exact) = matches.iter().find(|(o, _)| *o == name) {
        *exact
    } else if matches.len() > 1 {
        let poss = matches
            .iter()
            .map(|(o, _)| format!("'--{o}'"))
            .collect::<Vec<_>>()
            .join(" ");
        return Err(format!(
            "option '--{raw}' is ambiguous; possibilities: {poss}"
        ));
    } else {
        matches[0]
    };
    let (canon, kind) = chosen;
    if has_eq {
        return Err(format!("option '--{canon}' doesn't allow an argument"));
    }
    Ok(match kind {
        LongOpt::Portability => LongOpt::Portability,
        LongOpt::Help => LongOpt::Help,
        LongOpt::Version => LongOpt::Version,
    })
}

/// Whether the resolved LC_MESSAGES locale name starts with "en_", which
/// suppresses the translation-bugs line in GNU --help output
/// (coreutils emit_ancillary_info). LC_ALL > LC_MESSAGES > LANG; an
/// "en_*" locale that is not installed resolves to "C" instead.
fn lc_messages_is_en() -> bool {
    let candidate = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|v| !v.is_empty())
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_else(|| "C".to_string());
    candidate.starts_with("en_") && locale_installed(&candidate)
}

fn locale_installed(name: &str) -> bool {
    use std::sync::OnceLock;
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    let list = LIST.get_or_init(|| {
        std::process::Command::new("locale")
            .arg("-a")
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    });
    let want = split_locale(name);
    list.iter()
        .map(|e| split_locale(e.trim()))
        .any(|(l, c)| l == want.0 && c == want.1)
}

fn split_locale(name: &str) -> (String, String) {
    match name.split_once('.') {
        Some((l, c)) => (l.to_string(), normalize_codeset(c)),
        None => (name.to_string(), String::new()),
    }
}

fn normalize_codeset(codeset: &str) -> String {
    codeset
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Insert the translation-bugs line after the online-help footer when
/// the locale calls for it, mirroring coreutils emit_ancillary_info().
fn with_translation_line(help: &str) -> String {
    if lc_messages_is_en() {
        return help.to_string();
    }
    const ANCHOR: &str = "GNU coreutils online help: <https://www.gnu.org/software/coreutils/>\n";
    help.replacen(
        ANCHOR,
        &format!("{ANCHOR}Report any translation bugs to <https://translationproject.org/team/>\n"),
        1,
    )
}

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();

    let mut basic = false;
    let mut extra = false;
    let mut operands: Vec<OsString> = Vec::new();

    // getopt_long with optstring "+pP": POSIX ordering — option
    // processing stops at the first non-option argument.
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let bytes = a.as_bytes();
        if bytes.len() < 2 || bytes[0] != b'-' {
            // First non-option: everything from here is an operand.
            operands.extend(args[i..].iter().cloned());
            break;
        }
        if bytes == b"--" {
            operands.extend(args[i + 1..].iter().cloned());
            break;
        }
        if bytes[1] == b'-' {
            let rest = &bytes[2..];
            let eqpos = rest.iter().position(|&b| b == b'=');
            let name_b = match eqpos {
                Some(p) => &rest[..p],
                None => rest,
            };
            let name = String::from_utf8_lossy(name_b).into_owned();
            let raw = String::from_utf8_lossy(rest).into_owned();
            match resolve_long(&name, eqpos.is_some(), &raw) {
                Ok(LongOpt::Help) => {
                    print!("{}", with_translation_line(&usage_full()));
                    return ExitCode::SUCCESS;
                }
                Ok(LongOpt::Version) => {
                    print!("{}", version());
                    return ExitCode::SUCCESS;
                }
                Ok(LongOpt::Portability) => {
                    basic = true;
                    extra = true;
                }
                Err(e) if e.is_empty() => {}
                Err(e) => return fail(&e),
            }
            i += 1;
            continue;
        }
        // short option cluster "pP"
        let mut j = 1;
        let mut bad: Option<u8> = None;
        while j < bytes.len() {
            match bytes[j] {
                b'p' => basic = true,
                b'P' => extra = true,
                c => {
                    bad = Some(c);
                    break;
                }
            }
            j += 1;
        }
        if let Some(c) = bad {
            // GNU getopt prints the raw option byte, not a decoded char.
            let mut err = std::io::stderr().lock();
            let _ = write!(err, "{}: invalid option -- '", prog());
            let _ = err.write_all(&[c]);
            let _ = writeln!(err, "'");
            let _ = write!(err, "{}", try_help());
            return ExitCode::from(1);
        }
        i += 1;
    }

    if operands.is_empty() {
        return fail("missing operand");
    }

    let mut ok = true;
    for name in &operands {
        let bytes = name.as_bytes();
        let (good, diags) = validate_file_name(bytes, basic, extra);
        for d in &diags {
            emit_diag(d);
        }
        ok &= good;
    }

    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
