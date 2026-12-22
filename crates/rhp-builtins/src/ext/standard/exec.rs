//! ext/standard/exec.c: `exec`, `system`, `passthru`, `shell_exec`,
//! `escapeshellarg`/`escapeshellcmd` and `proc_nice`, over the spawning in
//! [`super::proc_open`].

use std::os::fd::{AsRawFd, OwnedFd};

use rhp_values::ops::deref;
use rhp_values::{PhpArray, Value};

use crate::ext::standard::proc_open::{
    close_status, consume_stream_id, make_pipe, spawn, waitpid_retry, write_ref, zpp_path, Desc,
    SpawnCmd,
};
use crate::main::streams::errno;
use crate::zend::zpp::zpp_long;
use crate::{Host, Thrown};

/// `popen(cmd, "r")`: run `/bin/sh -c cmd` with its stdout on a pipe; stdin
/// and stderr are inherited. Returns (read end, pid).
fn popen_read(cmd: &[u8]) -> Option<(OwnedFd, libc::pid_t)> {
    let (r, w) = make_pipe()?;
    let descs = [Desc {
        index: 1,
        childend: w,
        parentend: None,
    }];
    let pid = spawn(SpawnCmd::Shell(cmd), &descs, None, None).ok()?;
    drop(descs);
    Some((r, pid))
}

fn read_fd_to_end(fd: &OwnedFd, mut each: impl FnMut(&[u8])) {
    let mut buf = vec![0u8; 8192];
    loop {
        let n = unsafe {
            libc::read(
                fd.as_raw_fd(),
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
            )
        };
        if n > 0 {
            each(&buf[..n as usize]);
        } else if n == 0 || errno() != libc::EINTR {
            break;
        }
    }
}

// ---------------------------------------------------------------------------
// exec / system / passthru / shell_exec
// ---------------------------------------------------------------------------

/// php's `strip_trailing_whitespace` (C `isspace`).
fn strip_trailing_ws(b: &[u8]) -> &[u8] {
    let mut l = b.len();
    while l > 0 && matches!(b[l - 1], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        l -= 1;
    }
    &b[..l]
}

/// `php_exec`: mode 0 = exec (last line), 1 = system (echo lines), 2 = exec
/// with an output array, 3 = passthru (raw). Returns (return value, status).
fn php_exec(host: &mut dyn Host, mode: u8, cmd: &[u8], out: &mut Option<PhpArray>) -> (Value, i64) {
    let Some((fd, pid)) = popen_read(cmd) else {
        return (Value::Bool(false), -1);
    };
    consume_stream_id(host, &fd);
    let mut ret = Value::str(Vec::new());
    if mode == 3 {
        read_fd_to_end(&fd, |chunk| host.write_out(chunk));
    } else {
        let mut data = Vec::new();
        read_fd_to_end(&fd, |chunk| data.extend_from_slice(chunk));
        let mut last: Option<&[u8]> = None;
        let mut start = 0;
        while start < data.len() {
            let end = data[start..]
                .iter()
                .position(|&b| b == b'\n')
                .map(|i| start + i + 1)
                .unwrap_or(data.len());
            let line = &data[start..end];
            match mode {
                1 => host.write_out(line),
                2 => {
                    if let Some(a) = out.as_mut() {
                        a.push(Value::str(strip_trailing_ws(line)));
                    }
                }
                _ => {}
            }
            last = Some(line);
            start = end;
        }
        if let Some(l) = last {
            ret = Value::str(strip_trailing_ws(l));
        }
    }
    drop(fd);
    let (r, st) = waitpid_retry(pid, 0);
    let status = if r <= 0 { -1 } else { close_status(st) };
    (ret, status)
}

fn exec_family(host: &mut dyn Host, args: &[Value], fname: &str) -> Result<Value, Thrown> {
    let cmd = zpp_path(args, 0, fname, "command")?;
    if cmd.is_empty() {
        return Err(Thrown::error(
            "ValueError",
            format!("{fname}(): Argument #1 ($command) must not be empty"),
        ));
    }
    let (mode, code_idx) = match fname {
        "exec" => (if args.len() > 1 { 2 } else { 0 }, 2),
        "system" => (1, 1),
        _ => (3, 1),
    };
    let mut out = None;
    if mode == 2 {
        out = Some(match deref(&args[1]) {
            Value::Array(a) => a,
            _ => PhpArray::new(),
        });
    }
    let (ret, status) = php_exec(host, mode, &cmd, &mut out);
    if let Some(a) = out {
        write_ref(args.get(1), Value::Array(a));
    }
    if args.len() > code_idx {
        write_ref(args.get(code_idx), Value::Int(status));
    }
    // passthru returns null on success (php 8.2+), false on failure.
    if mode == 3 {
        return Ok(if matches!(ret, Value::Bool(false)) {
            ret
        } else {
            Value::Null
        });
    }
    Ok(ret)
}

fn fn_exec(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    exec_family(host, args, "exec")
}

fn fn_system(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    exec_family(host, args, "system")
}

fn fn_passthru(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    exec_family(host, args, "passthru")
}

fn fn_shell_exec(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let cmd = zpp_path(args, 0, "shell_exec", "command")?;
    if cmd.is_empty() {
        return Err(Thrown::error(
            "ValueError",
            "shell_exec(): Argument #1 ($command) must not be empty",
        ));
    }
    let Some((fd, pid)) = popen_read(&cmd) else {
        return Ok(Value::Bool(false));
    };
    consume_stream_id(host, &fd);
    let mut data = Vec::new();
    read_fd_to_end(&fd, |c| data.extend_from_slice(c));
    drop(fd);
    waitpid_retry(pid, 0);
    Ok(if data.is_empty() {
        Value::Null
    } else {
        Value::str(data)
    })
}

// ---------------------------------------------------------------------------
// escapeshellarg / escapeshellcmd
// ---------------------------------------------------------------------------

extern "C" {
    fn mbrlen(s: *const libc::c_char, n: usize, ps: *mut MbState) -> usize;
}

/// php's `BG(mblen_state)`: an `mbstate_t` (128 bytes on macOS, 8 on glibc
/// and musl), all zero in the initial state.
#[repr(C, align(8))]
struct MbState([u8; 128]);

impl MbState {
    const INITIAL: MbState = MbState([0; 128]);

    /// `php_mblen`: the length of the character at the start of `s` in the
    /// LC_CTYPE locale, or negative when it is invalid or incomplete.
    fn mblen(&mut self, s: &[u8]) -> i32 {
        // SAFETY: `s` is readable for its length and the state is a valid
        // mbstate_t: zeroed, or as mbrlen left it.
        unsafe { mbrlen(s.as_ptr().cast(), s.len(), self) as i32 }
    }
}

/// `php_escape_shell_mb_has_syntax`: a multibyte character has a byte the
/// shell can read as syntax.
fn mb_has_syntax(c: &[u8]) -> bool {
    c.iter().any(|&b| b < 0x80 && !b.is_ascii_digit())
}

/// `php_escape_shell_mb_is_bogus`: no multibyte encoding has trail bytes
/// below 0x30, but BSD libc accepts any trail byte for GBK, Big5, Shift_JIS
/// and EUC.
fn mb_is_bogus(c: &[u8]) -> bool {
    c[1..]
        .iter()
        .any(|&b| b < 0x30 || (c.len() > 2 && b < 0x80 && !b.is_ascii_digit()))
}

/// `php_escape_shell_split_digit`: split a digit from a preceding lead byte,
/// as they can start a GB18030 character.
fn split_digit(out: &mut Vec<u8>, quote: u8) {
    if let [.., lead, digit] = out[..] {
        if digit.is_ascii_digit() && lead >= 0x80 {
            out.pop();
            out.extend_from_slice(&[quote, quote, digit]);
        }
    }
}

/// `php_escape_shell_cmd_sync`: keep a preceding lead byte from taking the
/// next byte as part of its character.
fn cmd_sync(out: &mut Vec<u8>, quote: u8) {
    if out.last().is_some_and(|&b| b >= 0x80) {
        out.extend_from_slice(&[quote, quote]);
    }
}

/// The characters of the string being escaped, as the loops of
/// `php_escape_shell_cmd` and `php_escape_shell_arg` split them.
struct Chars<'a> {
    s: &'a [u8],
    state: MbState,
    /// End of the last multibyte character in `s`.
    mb_end: usize,
}

impl<'a> Chars<'a> {
    fn new(s: &'a [u8]) -> Self {
        Chars {
            s,
            state: MbState::INITIAL,
            mb_end: 0,
        }
    }

    /// How many bytes at `x` to take together; `None` skips the byte. The
    /// bytes of a character that can hold shell syntax come one by one.
    fn len_at(&mut self, x: usize) -> Option<usize> {
        if x < self.mb_end {
            return Some(1);
        }
        let n = self.state.mblen(&self.s[x..]);
        if n < 0 {
            self.state = MbState::INITIAL;
            return None;
        }
        let n = n as usize;
        if n > 1 {
            let c = &self.s[x..x + n];
            // The lead byte of a character the libc should have rejected,
            // as glibc does.
            if mb_is_bogus(c) {
                self.state = MbState::INITIAL;
                return None;
            }
            self.mb_end = x + n;
            if !mb_has_syntax(c) {
                return Some(n);
            }
        }
        Some(1)
    }
}

/// `php_escape_shell_arg`.
fn escape_shell_arg(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + 2);
    out.push(b'\'');
    let mut chars = Chars::new(s);
    // End of the last multibyte character in `out`, which is not split.
    let mut mb_out = 0;
    let mut x = 0;
    while x < s.len() {
        let Some(n) = chars.len_at(x) else {
            x += 1;
            continue;
        };
        if n > 1 {
            out.extend_from_slice(&s[x..x + n]);
            x += n;
            mb_out = out.len();
            continue;
        }
        if s[x] == b'\'' {
            if out.len() != mb_out {
                split_digit(&mut out, b'\'');
            }
            out.extend_from_slice(b"'\\'");
        }
        out.push(s[x]);
        x += 1;
    }
    if out.len() != mb_out {
        split_digit(&mut out, b'\'');
    }
    out.push(b'\'');
    out
}

/// `php_escape_shell_cmd`.
pub(crate) fn escape_shell_cmd(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2);
    let mut chars = Chars::new(s);
    // The quote of the quoted span `x` is in.
    let mut p: Option<u8> = None;
    let mut x = 0;
    while x < s.len() {
        let Some(n) = chars.len_at(x) else {
            x += 1;
            continue;
        };
        if n > 1 {
            out.extend_from_slice(&s[x..x + n]);
            x += n;
            continue;
        }
        let c = s[x];
        // A digit after a lead byte can start a GB18030 character that takes
        // the next byte.
        if c.is_ascii_digit() {
            cmd_sync(&mut out, p.unwrap_or(b'\''));
        }
        match c {
            b'"' | b'\'' => {
                if p.is_none() && s[x + 1..].contains(&c) {
                    p = Some(c);
                } else if p == Some(c) {
                    p = None;
                } else {
                    cmd_sync(&mut out, p.unwrap_or(b'\''));
                    out.push(b'\\');
                }
                out.push(c);
            }
            b'#' | b'&' | b';' | b'`' | b'|' | b'*' | b'?' | b'~' | b'<' | b'>' | b'^' | b'('
            | b')' | b'[' | b']' | b'{' | b'}' | b'$' | b'\\' | b'\n' | 0xFF => match p {
                // Leave the quoted string, where the backslash would be kept.
                Some(q) if x < chars.mb_end => out.extend_from_slice(&[q, b'\\', c, q]),
                _ => {
                    cmd_sync(&mut out, p.unwrap_or(b'\''));
                    out.push(b'\\');
                    out.push(c);
                }
            },
            _ => out.push(c),
        }
        x += 1;
    }
    out
}

/// exec.c's `cmd_max_len`: `sysconf(_SC_ARG_MAX)`.
fn cmd_max_len() -> usize {
    // SAFETY: sysconf only reads a system limit.
    match unsafe { libc::sysconf(libc::_SC_ARG_MAX) } {
        n if n > 0 => n as usize,
        _ => 4096,
    }
}

/// The length checks of `php_escape_shell_cmd` / `php_escape_shell_arg`.
fn escape_checked(s: &[u8], what: &str, escape: fn(&[u8]) -> Vec<u8>) -> Result<Value, Thrown> {
    let max = cmd_max_len();
    if s.len() > max - 3 {
        return Err(Thrown::error(
            "ValueError",
            format!("{what} exceeds the allowed length of {max} bytes"),
        ));
    }
    let out = escape(s);
    if out.len() > max + 1 {
        return Err(Thrown::error(
            "ValueError",
            format!(
                "Escaped {} exceeds the allowed length of {max} bytes",
                what.to_ascii_lowercase()
            ),
        ));
    }
    Ok(Value::str(out))
}

fn fn_escapeshellarg(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let s = zpp_path(args, 0, "escapeshellarg", "arg")?;
    escape_checked(&s, "Argument", escape_shell_arg)
}

fn fn_escapeshellcmd(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let s = zpp_path(args, 0, "escapeshellcmd", "command")?;
    escape_checked(&s, "Command", escape_shell_cmd)
}

fn fn_proc_nice(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let pri = zpp_long(host, args, 0, "proc_nice", "priority")?;
    unsafe {
        *libc_errno() = 0;
        libc::nice(pri as i32);
        if *libc_errno() == 0 {
            return Ok(Value::Bool(true));
        }
    }
    crate::warn(
        host,
        "proc_nice",
        "Only a super user may attempt to increase the priority of a process",
    )?;
    Ok(Value::Bool(false))
}

#[cfg(target_os = "macos")]
unsafe fn libc_errno() -> *mut i32 {
    libc::__error()
}

#[cfg(not(target_os = "macos"))]
unsafe fn libc_errno() -> *mut i32 {
    libc::__errno_location()
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("proc_nice", fn_proc_nice),
            ("exec", fn_exec),
            ("system", fn_system),
            ("passthru", fn_passthru),
            ("shell_exec", fn_shell_exec),
            ("escapeshellarg", fn_escapeshellarg),
            ("escapeshellcmd", fn_escapeshellcmd),
        ],
    );
}
