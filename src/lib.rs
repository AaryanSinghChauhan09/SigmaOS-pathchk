// SPDX-License-Identifier: GPL-3.0-or-later
//! Faithful port of GNU coreutils `pathchk` (src/pathchk.c) including
//! the gnulib `quotearg` styles it uses for diagnostics:
//! `quotef` (shell-escape + colon), `quoteaf` (shell-escape-always)
//! and `quote`/locale style.

#![warn(missing_docs)]

use std::sync::OnceLock;

// ------------------------------------------------------------------
// Locale detection (gnulib gettext_quote / MB_CUR_MAX)
// ------------------------------------------------------------------

/// Whether the locale codeset is UTF-8 (single-byte locales get ''
/// quotes and per-byte isprint checks, like MB_CUR_MAX == 1).
pub fn is_utf8_locale() -> bool {
    static UTF8: OnceLock<bool> = OnceLock::new();
    *UTF8.get_or_init(|| {
        // SAFETY: one-time locale probe at first use.
        unsafe {
            libc::setlocale(libc::LC_ALL, b"\0".as_ptr() as *const libc::c_char);
            let cs = libc::nl_langinfo(libc::CODESET);
            if cs.is_null() {
                return false;
            }
            let v = std::ffi::CStr::from_ptr(cs).to_string_lossy();
            let u = v.to_ascii_uppercase();
            u.contains("UTF-8") || u.contains("UTF8")
        }
    })
}

fn unibyte_locale() -> bool {
    !is_utf8_locale()
}

// ------------------------------------------------------------------
// quotearg: faithful port of quotearg_buffer_restyled for the styles
// pathchk needs (shell_escape+colon, shell_escape_always, locale).
// ------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum QStyle {
    /// Resolved shell_always_quoting_style (all shell styles resolve
    /// to this inside quotearg_buffer_restyled).
    ShellAlways,
    /// c_quoting_style (single-quote restyle).
    CQuote,
    /// locale_quoting_style.
    Locale,
}

struct QState {
    out: Vec<u8>,
    elide: bool,
    style: QStyle,
    escaping: bool,
    pending_shell_escape_end: bool,
    encountered_single_quote: bool,
    all_compat: bool,
    unibyte: bool,
    qtt_colon: bool,
}

impl QState {
    #[inline]
    fn store(&mut self, c: u8) {
        self.out.push(c);
    }

    /// START_ESC — Err means C `goto force_outer_quoting_style`.
    fn start_esc(&mut self) -> Result<(), ()> {
        if self.elide {
            return Err(());
        }
        self.escaping = true;
        if self.style == QStyle::ShellAlways && !self.pending_shell_escape_end {
            self.store(b'\'');
            self.store(b'$');
            self.store(b'\'');
            self.pending_shell_escape_end = true;
        }
        self.store(b'\\');
        Ok(())
    }

    /// END_ESC — runs before every store_c.
    fn end_esc(&mut self) {
        if self.pending_shell_escape_end && !self.escaping {
            self.store(b'\'');
            self.store(b'\'');
            self.pending_shell_escape_end = false;
        }
    }
}

/// UTF-8 quote marks for locale_quoting_style (gettext_quote fallback).
fn locale_quotes() -> (&'static [u8], &'static [u8]) {
    if is_utf8_locale() {
        ("\u{2018}".as_bytes(), "\u{2019}".as_bytes())
    } else {
        (b"'", b"'")
    }
}

/// scan one char / multibyte sequence: (length, printable)
fn scan_mb(arg: &[u8], i: usize, unibyte: bool) -> (usize, bool) {
    if unibyte {
        let c = arg[i];
        return (1, (0x20..=0x7e).contains(&c));
    }
    let rest = &arg[i..];
    match std::str::from_utf8(rest) {
        Ok(s) => {
            let ch = s.chars().next().unwrap();
            (ch.len_utf8(), is_c32print(ch))
        }
        Err(e) => {
            let v = e.valid_up_to();
            if v > 0 {
                let ch = std::str::from_utf8(&rest[..v])
                    .unwrap()
                    .chars()
                    .next()
                    .unwrap();
                (ch.len_utf8(), is_c32print(ch))
            } else {
                (1, false)
            }
        }
    }
}

/// Approximation of gnulib c32isprint.
fn is_c32print(ch: char) -> bool {
    !ch.is_control()
}

/// Result of one quotearg_buffer_restyled pass: output bytes plus the
/// state variables that persist across C's `goto process_input`
/// re-run (pending_shell_escape_end, encountered_single_quote,
/// all_c_and_shell_quote_compat are declared before the label in
/// coreutils 9.4's quotearg.c and therefore carry over).
#[derive(Default)]
pub struct QResult {
    out: Vec<u8>,
    pending_end: bool,
    all_compat: bool,
    encountered_sq: bool,
}

/// One pass of quotearg_buffer_restyled.
/// `pending0` seeds pending_shell_escape_end (nonzero only on the
/// C-faithful re-run after the single-quote scan pass).
/// Err(()) == C `goto force_outer_quoting_style`.
fn quotearg_pass(
    arg: &[u8],
    elide: bool,
    style: QStyle,
    qtt_colon: bool,
    pending0: bool,
) -> Result<QResult, ()> {
    let n = arg.len();
    let (left_quote, right_quote) = if style == QStyle::Locale {
        locale_quotes()
    } else {
        (&b"'"[..], &b"'"[..])
    };
    // quote_string: c/shell styles use "'" (shell) or "\"" (c);
    // locale uses right_quote.
    let quote_string: &[u8] = match style {
        QStyle::CQuote => b"\"",
        QStyle::Locale => right_quote,
        _ => b"'",
    };
    // is_shell: C `quoting_style == shell_always_quoting_style` after
    // style resolution — true for both ShellAlways and CQuote? No:
    // CQuote is the literal c_quoting_style, not shell_always.
    let is_shell = style == QStyle::ShellAlways;

    let mut q = QState {
        out: Vec::new(),
        elide,
        style,
        escaping: false,
        pending_shell_escape_end: pending0,
        encountered_single_quote: false,
        all_compat: true,
        unibyte: unibyte_locale(),
        qtt_colon,
    };

    // ---- style-resolution switch ----
    match style {
        QStyle::CQuote => {
            if !elide {
                q.store(b'"');
            }
        }
        QStyle::Locale => {
            if !elide {
                for &b in left_quote {
                    q.store(b);
                }
            }
        }
        QStyle::ShellAlways => {
            if !elide {
                q.store(b'\'');
            }
        }
    }

    let mut i = 0usize;
    while i < n {
        q.escaping = false;
        let mut is_right_quote = false;
        // backslash_escapes && style != shell_always && quote_string_len
        // && memeq(arg+i, quote_string)
        if style != QStyle::ShellAlways
            && !quote_string.is_empty()
            && arg[i..].starts_with(quote_string)
        {
            if elide {
                return Err(());
            }
            is_right_quote = true;
        }

        let c = arg[i];
        let mut compat = false;
        let mut esc: Option<u8> = None;
        let mut mb: Option<(usize, bool)> = None;
        let mut pre: Option<&'static [u8]> = None;

        match c {
            0 => {
                q.start_esc()?;
                if style != QStyle::ShellAlways && i + 1 < n && arg[i + 1].is_ascii_digit() {
                    q.store(b'0');
                    q.store(b'0');
                }
                // c = '0' → store_c stores '0' after the escape prefix
                q.end_esc();
                q.store(b'0');
                if !compat {
                    q.all_compat = false;
                }
                i += 1;
                continue;
            }
            b'?' => {
                // trigraph split only for c_quoting_style with
                // QA_SPLIT_TRIGRAPHS — never set for our callers.
                if is_shell && elide {
                    return Err(());
                }
            }
            0x07 => esc = Some(b'a'),
            0x08 => esc = Some(b'b'),
            0x0c => esc = Some(b'f'),
            b'\n' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b'n');
            }
            b'\r' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b'r');
            }
            b'\t' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b't');
            }
            0x0b => esc = Some(b'v'),
            b'\\' => {
                if is_shell {
                    if elide {
                        return Err(());
                    }
                    // goto store_c: raw backslash
                } else {
                    esc = Some(b'\\');
                }
            }
            b'{' | b'}' => {
                if n == 1 {
                    // isolated → falls into #/~ group → i==0 →
                    // space/special group
                    compat = true;
                    if is_shell && elide {
                        return Err(());
                    }
                }
            }
            b'#' | b'~' => {
                if i == 0 {
                    compat = true;
                    if is_shell && elide {
                        return Err(());
                    }
                }
            }
            b' ' => {
                compat = true;
                if is_shell && elide {
                    return Err(());
                }
            }
            b'!' | b'"' | b'$' | b'&' | b'(' | b')' | b'*' | b';' | b'<' | b'=' | b'>' | b'['
            | b'^' | b'`' | b'|' => {
                if is_shell && elide {
                    return Err(());
                }
            }
            b'\'' => {
                q.encountered_single_quote = true;
                compat = true;
                if is_shell {
                    if elide {
                        return Err(());
                    }
                    pre = Some(b"'\\'");
                    q.pending_shell_escape_end = false;
                }
            }
            b'%'
            | b'+'
            | b','
            | b'-'
            | b'.'
            | b'/'
            | b'0'..=b'9'
            | b'A'..=b'Z'
            | b']'
            | b'_'
            | b'a'..=b'z'
            | b':' => {
                compat = true;
            }
            _ => {
                mb = Some(scan_mb(arg, i, q.unibyte));
            }
        }

        if let Some((m, printable)) = mb {
            compat = printable;
            if 1 < m || (!printable) {
                // multibyte sequence or unprintable unibyte char
                let ilim = i + m;
                let mut j = i;
                let mut cc = arg[j];
                loop {
                    if !printable {
                        q.start_esc()?;
                        q.store(b'0' + (cc >> 6));
                        q.store(b'0' + ((cc >> 3) & 7));
                        cc = b'0' + (cc & 7);
                    } else if is_right_quote {
                        q.store(b'\\');
                        is_right_quote = false;
                    }
                    if ilim <= j + 1 {
                        break;
                    }
                    q.end_esc();
                    q.store(cc);
                    j += 1;
                    cc = arg[j];
                }
                q.end_esc();
                q.store(cc);
                if !compat {
                    q.all_compat = false;
                }
                i = j + 1;
                continue;
            }
        }

        // quote_these_too escape: consulted when
        // ((backslash_escapes && style != shell_always) || elide)
        // && quote_these_too && bit(c).  backslash_escapes and
        // quote_string_len are always true for our styles; only ':'
        // is ever flagged.
        if !is_right_quote && (!is_shell || elide) && q.qtt_colon && c == b':' {
            q.start_esc()?;
            q.end_esc();
            q.store(b':');
            if !compat {
                q.all_compat = false;
            }
            i += 1;
            continue;
        }

        if let Some(p) = pre {
            for &b in p {
                q.store(b);
            }
        }
        if esc.is_some() {
            q.start_esc()?;
        }
        q.end_esc();
        q.store(esc.unwrap_or(c));
        if !compat {
            q.all_compat = false;
        }
        i += 1;
    }

    if q.out.is_empty() && is_shell && elide {
        return Err(());
    }

    // closing quote_string
    if !elide {
        for &b in quote_string {
            q.store(b);
        }
    }
    Ok(QResult {
        out: q.out,
        pending_end: q.pending_shell_escape_end,
        all_compat: q.all_compat,
        encountered_sq: q.encountered_single_quote,
    })
}

/// Non-elide shell_always pass with the C-faithful single-quote
/// handling: a scan pass detects whether every character is compatible
/// with both C and shell quoting; if so the result is restyled to
/// c_quoting_style, otherwise the pass re-runs with
/// pending_shell_escape_end carried over from the scan.
fn quotearg_shell_full(arg: &[u8], qtt_colon: bool) -> Vec<u8> {
    let r = quotearg_pass(arg, false, QStyle::ShellAlways, qtt_colon, false).unwrap_or_default();
    if !r.encountered_sq {
        return r.out;
    }
    if r.all_compat {
        return quotearg_pass(arg, false, QStyle::CQuote, qtt_colon, false)
            .map(|x| x.out)
            .unwrap_or_default();
    }
    quotearg_pass(arg, false, QStyle::ShellAlways, qtt_colon, r.pending_end)
        .map(|x| x.out)
        .unwrap_or_default()
}

/// quotef(): shell-escape quoting with ':' in quote_these_too.
/// Used for file-name diagnostics (coreutils quotef).
pub fn quotef(name: &[u8]) -> Vec<u8> {
    match quotearg_pass(name, true, QStyle::ShellAlways, true, false) {
        Ok(v) => v.out,
        Err(()) => quotearg_shell_full(name, false),
    }
}

/// quoteaf(): shell_escape_always_quoting_style — always '…' quoted,
/// restyled to "…" when a single quote is the only problem.
pub fn quoteaf(name: &[u8]) -> Vec<u8> {
    quotearg_shell_full(name, false)
}

/// quote(): locale_quoting_style — always quoted, C-style escapes.
pub fn quote_locale(name: &[u8]) -> Vec<u8> {
    quotearg_pass(name, false, QStyle::Locale, false, false)
        .map(|x| x.out)
        .unwrap_or_default()
}

// ------------------------------------------------------------------
// pathchk core (validate_file_name and helpers)
// ------------------------------------------------------------------

const POSIX_PATH_MAX: usize = 256; // _POSIX_PATH_MAX
const POSIX_NAME_MAX: usize = 14; // _POSIX_NAME_MAX
const NAME_MAX_MINIMUM: usize = 255; // _XOPEN_NAME_MAX on Linux
const PATH_MAX_MINIMUM: usize = 4096; // _XOPEN_PATH_MAX on Linux
const IDX_MAX: usize = usize::MAX / 2;

/// Return the address-equivalent start of the next file name component.
fn component_start(f: &[u8], mut i: usize) -> usize {
    while i < f.len() && f[i] == b'/' {
        i += 1;
    }
    i
}

/// Size of the component starting at index `i` (must be nonempty).
fn component_len(f: &[u8], i: usize) -> usize {
    let mut len = 1;
    while i + len < f.len() && f[i + len] != b'/' {
        len += 1;
    }
    len
}

/// -P check: any '-' at start of file or right after '/'.
pub fn no_leading_hyphen(file: &[u8]) -> bool {
    for (idx, &b) in file.iter().enumerate() {
        if b == b'-' && (idx == 0 || file[idx - 1] == b'/') {
            return false;
        }
    }
    true
}

/// -p check: only "/A-Za-z0-9._-" allowed.
pub fn portable_chars_only(file: &[u8]) -> Result<(), usize> {
    let validlen = file
        .iter()
        .position(|&b| {
            !(b == b'/' || b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
        })
        .unwrap_or(file.len());
    if validlen < file.len() {
        return Err(validlen);
    }
    Ok(())
}

/// mbrlen equivalent for the invalid char: length of the multibyte
/// sequence starting at `s`, or (size_t)-1/-2 handling like gnulib:
/// returns charlen used for quoting (<= MB_LEN_MAX ? charlen : 1).
fn mbrlen_len(s: &[u8]) -> usize {
    if unibyte_locale() {
        return 1;
    }
    match std::str::from_utf8(s) {
        Ok(v) => v.chars().next().map(|c| c.len_utf8()).unwrap_or(1),
        Err(e) => {
            let v = e.valid_up_to();
            if v > 0 {
                std::str::from_utf8(&s[..v])
                    .ok()
                    .and_then(|x| x.chars().next())
                    .map(|c| c.len_utf8())
                    .unwrap_or(1)
            } else {
                // invalid or incomplete sequence: mbrlen fails →
                // caller quotes 1 byte
                1
            }
        }
    }
}

fn pathconf_name_max(dir: &[u8]) -> Result<Option<i64>, i32> {
    let mut buf = dir.to_vec();
    buf.push(0);
    set_errno(0);
    // SAFETY: buf is NUL-terminated; pathconf only reads it.
    let r = unsafe { libc::pathconf(buf.as_ptr() as *const libc::c_char, libc::_PC_NAME_MAX) };
    if r < 0 {
        Err(get_errno())
    } else {
        Ok(Some(r))
    }
}

fn pathconf_path_max(dir: &[u8]) -> Result<i64, i32> {
    let mut buf = dir.to_vec();
    buf.push(0);
    set_errno(0);
    // SAFETY: buf is NUL-terminated; pathconf only reads it.
    let r = unsafe { libc::pathconf(buf.as_ptr() as *const libc::c_char, libc::_PC_PATH_MAX) };
    if r < 0 {
        Err(get_errno())
    } else {
        Ok(r)
    }
}

/// lstat(2): Ok(true) exists, Err(errno) otherwise.
fn lstat_ok(file: &[u8]) -> Result<bool, i32> {
    let mut buf = file.to_vec();
    buf.push(0);
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: buf NUL-terminated path; st valid stat buffer.
    let rc = unsafe { libc::lstat(buf.as_ptr() as *const libc::c_char, &mut st) };
    if rc == 0 {
        Ok(true)
    } else {
        Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
    }
}

/// errno_location for pathconf's errno==0 "indeterminate" semantics.
fn get_errno() -> i32 {
    // SAFETY: __errno_location is always available on Linux.
    unsafe { *libc::__errno_location() }
}

fn set_errno(v: i32) {
    // SAFETY: __errno_location is always available on Linux.
    unsafe {
        *libc::__errno_location() = v;
    }
}

/// A diagnostic emitted while validating (prog prefix added by caller).
pub enum Diag {
    /// error(0, errno, fmt, ...) style: message + optional errno text
    WithErrno(String, i32),
    /// plain message
    Msg(String),
}

/// Validate one file name. Returns (ok, diagnostics in order).
pub fn validate_file_name(
    file: &[u8],
    check_basic_portability: bool,
    check_extra_portability: bool,
) -> (bool, Vec<Diag>) {
    let mut diags = Vec::new();
    let filelen = file.len();

    if check_extra_portability && !no_leading_hyphen(file) {
        diags.push(Diag::Msg(format!(
            "leading '-' in a component of file name {}",
            String::from_utf8_lossy(&quoteaf(file))
        )));
        return (false, diags);
    }

    if (check_basic_portability || check_extra_portability) && filelen == 0 {
        diags.push(Diag::Msg("empty file name".to_string()));
        return (false, diags);
    }

    // True if the file is known to exist (only probed in !basic mode).
    let mut file_exists = false;

    if check_basic_portability {
        if let Err(invalid) = portable_chars_only(file) {
            let charlen = mbrlen_len(&file[invalid..]);
            let ch = quote_locale(&file[invalid..invalid + charlen.min(file.len() - invalid)]);
            diags.push(Diag::Msg(format!(
                "non-portable character {} in file name {}",
                String::from_utf8_lossy(&ch),
                String::from_utf8_lossy(&quoteaf(file))
            )));
            return (false, diags);
        }
    } else {
        match lstat_ok(file) {
            Ok(_) => file_exists = true,
            Err(e) => {
                if e != libc::ENOENT || filelen == 0 {
                    diags.push(Diag::WithErrno(
                        String::from_utf8_lossy(&quotef(file)).into_owned(),
                        e,
                    ));
                    return (false, diags);
                }
            }
        }
    }

    if check_basic_portability || (!file_exists && PATH_MAX_MINIMUM <= filelen) {
        // C keeps maxsize signed: pathconf may yield -1 (indeterminate,
        // errno==0) which then always satisfies maxsize <= filelen.
        let maxsize: i64 = if check_basic_portability {
            POSIX_PATH_MAX as i64
        } else {
            let dir: &[u8] = if file.first() == Some(&b'/') {
                b"/"
            } else {
                b"."
            };
            match pathconf_path_max(dir) {
                Ok(s) => s.min(IDX_MAX as i64),
                Err(0) => -1,
                Err(e) => {
                    diags.push(Diag::WithErrno(
                        format!(
                            "{}: unable to determine maximum file name length",
                            String::from_utf8_lossy(dir)
                        ),
                        e,
                    ));
                    return (false, diags);
                }
            }
        };
        if maxsize <= filelen as i64 {
            diags.push(Diag::Msg(format!(
                "limit {} exceeded by length {} of file name {}",
                maxsize - 1,
                filelen,
                String::from_utf8_lossy(&quoteaf(file))
            )));
            return (false, diags);
        }
    }

    let mut check_component_lengths = check_basic_portability;
    if !check_component_lengths && !file_exists {
        let mut start = 0usize;
        loop {
            start = component_start(file, start);
            if start >= file.len() {
                break;
            }
            let length = component_len(file, start);
            if NAME_MAX_MINIMUM < length {
                check_component_lengths = true;
                break;
            }
            start += length;
        }
    }

    if check_component_lengths {
        let mut name_max = NAME_MAX_MINIMUM;
        let mut known_name_max: usize = if check_basic_portability {
            POSIX_NAME_MAX
        } else {
            0
        };

        let mut start = 0usize;
        loop {
            start = component_start(file, start);
            if start >= file.len() {
                break;
            }
            if known_name_max != 0 {
                name_max = known_name_max;
            } else {
                // dir = file prefix up to `start` ("." if start==0)
                let dir: Vec<u8> = if start == 0 {
                    b".".to_vec()
                } else {
                    file[..start].to_vec()
                };
                match pathconf_name_max(&dir) {
                    Ok(Some(len)) => {
                        name_max = (len.max(0) as usize).min(IDX_MAX);
                    }
                    Ok(None) => {}
                    Err(e) => {
                        if e == 0 {
                            name_max = IDX_MAX;
                        } else if e == libc::ENOENT {
                            known_name_max = name_max;
                        } else {
                            diags.push(Diag::WithErrno(
                                String::from_utf8_lossy(&quotef(&dir)).into_owned(),
                                e,
                            ));
                            return (false, diags);
                        }
                    }
                }
            }
            let length = component_len(file, start);
            if name_max < length {
                let comp = &file[start..start + length];
                diags.push(Diag::Msg(format!(
                    "limit {} exceeded by length {} of file name component {}",
                    name_max,
                    length,
                    String::from_utf8_lossy(&quote_locale(comp))
                )));
                return (false, diags);
            }
            start += length;
        }
    }

    (true, diags)
}
