// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for the SigmaOS `pathchk` port.

use sigmaos_pathchk::{quote_locale, quoteaf, quotef, validate_file_name};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::process::{Command, Output};

fn our_pathchk(args: &[&str]) -> Output {
    // arg0 "pathchk" so diagnostics match the reference prog name.
    let mut c = Command::new(env!("CARGO_BIN_EXE_pathchk"));
    c.arg0("pathchk").args(args);
    c.output().unwrap()
}

fn gnu_pathchk(args: &[&str]) -> Output {
    let mut c = Command::new("pathchk");
    c.arg0("pathchk").args(args);
    c.output().unwrap()
}

fn check(args: &[&str]) {
    let ours = our_pathchk(args);
    let gnu = gnu_pathchk(args);
    assert_eq!(ours.status.code(), gnu.status.code(), "rc for {args:?}");
    assert_eq!(ours.stdout, gnu.stdout, "stdout for {args:?}");
    assert_eq!(ours.stderr, gnu.stderr, "stderr for {args:?}");
}

#[test]
fn valid_names_pass() {
    for args in [
        &["a/b/c"][..],
        &["-p", "a/b/c"][..],
        &["-P", "a/b"][..],
        &["--portability", "a.b_c-d"][..],
        &["-p", "//a//b"][..],
        &["a", "b", "c/d"][..],
    ] {
        check(args);
    }
}

#[test]
fn portability_diagnostics() {
    // Space is non-portable under -p; quoted via quotef in the message.
    check(&["-p", "a b"]);
    check(&["-p", "a/b c"]);
    check(&["-P", "--", "-x"]);
    check(&["-p", ""]);
}

#[test]
fn quoting_surface() {
    // Names exercising shell-escape quoting incl. single quotes and
    // control bytes.
    for name in [
        "a b", "a'b", "a'b\u{1}", "\u{1}ab", "a\"b", "a$b", "a\\b", "a\tb", "中",
    ] {
        check(&["-p", name]);
        check(&[name]);
    }
}

#[test]
fn missing_operand() {
    let out = our_pathchk(&[]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("missing operand"));
    assert!(err.contains("Try 'pathchk --help'"));
}

#[test]
fn invalid_short_option() {
    let out = our_pathchk(&["-x"]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("invalid option -- 'x'"));
}

#[test]
fn non_ascii_option_byte_is_raw() {
    // GNU getopt reports the raw argv byte, not a decoded char.
    let name = OsStr::from_bytes(b"-\xe4\xb8\xad");
    let out = Command::new(env!("CARGO_BIN_EXE_pathchk"))
        .arg0("pathchk")
        .arg(name)
        .output()
        .unwrap();
    let gnu = Command::new("pathchk")
        .arg0("pathchk")
        .arg(name)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), gnu.status.code());
    assert_eq!(out.stderr, gnu.stderr);
}

#[test]
fn unrecognized_long_option() {
    let out = our_pathchk(&["--bogus"]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("unrecognized option '--bogus'"));
}

#[test]
fn help_and_version_shape() {
    let help = our_pathchk(&["--help"]);
    assert!(help.status.success());
    let s = String::from_utf8_lossy(&help.stdout);
    assert!(s.starts_with("Usage: "));
    assert!(s.contains("--portability"));

    let ver = our_pathchk(&["--version"]);
    assert!(ver.status.success());
    let s = String::from_utf8_lossy(&ver.stdout);
    assert!(s.starts_with("pathchk (GNU coreutils)"));
}

#[test]
fn validate_file_name_unit() {
    let (good, diags) = validate_file_name(b"ok-name_1.2", true, true);
    assert!(good);
    assert!(diags.is_empty());

    let (good, _) = validate_file_name(b"", true, false);
    assert!(!good);
}

#[test]
fn quotearg_wrappers() {
    // Simple names stay bare under quotef (shell-escape elides
    // outer quotes when possible) and quoted under quoteaf.
    assert_eq!(quotef(b"abc"), b"abc");
    assert_eq!(quoteaf(b"abc"), b"'abc'");
    // quoteaf restyles to C quoting when ' is the only problem.
    assert_eq!(quoteaf(b"a'b"), b"\"a'b\"");
    // Locale quoting uses Unicode quotes in UTF-8 locales.
    let lq = quote_locale("中".as_bytes());
    assert!(lq.len() > 3);
}
