//! The `ftp` extension: php-src ext/ftp (PHP License 3.01). The client is
//! [`ftp`] (ftp.c); this file is php_ftp.c, the `ftp_*` functions.
//! ext/standard's `ftp://` stream wrapper is separate code, as in php.
//!
//! A connection is the payload of its `FTP\Connection`, a [`Slot`]: NULL
//! once ftp_close() ran.

// (php's file names: ftp.c, php_ftp.c)
#[allow(clippy::module_inception)]
mod ftp;

use std::cell::RefCell;
use std::rc::Rc;

use rhp_values::ops::deref;
use rhp_values::{conv, ObjectHandle, PhpArray, Value};

use self::ftp::{Ftp, Op, FTPTYPE_ASCII, FTPTYPE_IMAGE};
use self::ftp::{PHP_FTP_FAILED, PHP_FTP_FINISHED, PHP_FTP_MOREDATA};
use crate::ext::standard::file;
use crate::host::NO_CONTEXT;
use crate::zend::object_handlers::{self, ClassHandlers, CloneObj, ObjectHandlers};
use crate::zend::zpp;
use crate::{Host, Thrown};

const FTP_DEFAULT_TIMEOUT: i64 = 90;
const PHP_FTP_OPT_TIMEOUT_SEC: i64 = 0;
const PHP_FTP_OPT_AUTOSEEK: i64 = 1;
const PHP_FTP_OPT_USEPASVADDRESS: i64 = 2;
const PHP_FTP_AUTORESUME: i64 = -1;
/// `(uint64_t) ((double) PHP_TIMEOUT_ULL_MAX / 1000000.0)`
const PHP_FTP_TIMEOUT_SEC_MAX: i64 = 18_446_744_073_709;

/// php_ftp_object
#[derive(Default)]
struct Slot {
    ftp: RefCell<Option<Rc<Ftp>>>,
}

pub(crate) static CLASSES: &[ClassHandlers] = &[ClassHandlers {
    class: "FTP\\Connection",
    handlers: &ObjectHandlers {
        clone_obj: CloneObj::None,
        free_obj_host: Some(free_obj),
        ..ObjectHandlers::STD
    },
    create_object: true,
}];

pub const PRELUDE_PHP: &str = include_str!("prelude.php");

/// ftp_object_destroy, for a connection still open: what closing it says.
fn free_obj(host: &mut dyn Host, h: &ObjectHandle) -> Result<(), Thrown> {
    let ftp = object_handlers::payload_of::<Slot>(h).and_then(|s| s.ftp.take());
    let Some(ftp) = ftp else {
        return Ok(());
    };
    let mut op = Op::new(host, "", ftp);
    op.close();
    op.finish(())
}

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).map(deref).unwrap_or(Value::Null)
}

fn string(args: &[Value], i: usize) -> Vec<u8> {
    conv::to_str(&arg(args, i)).to_vec()
}

fn long(args: &[Value], i: usize, default: i64) -> i64 {
    match arg(args, i) {
        Value::Null => default,
        v => conv::to_int(&v),
    }
}

/// `GET_FTPBUF` and the function's own work.
fn with(
    host: &mut dyn Host,
    fname: &str,
    args: &[Value],
    f: impl FnOnce(&mut Op) -> Result<Value, Thrown>,
) -> Result<Value, Thrown> {
    let ftp = object_handlers::payload::<Slot>(&arg(args, 0)).and_then(|s| s.ftp.borrow().clone());
    let Some(ftp) = ftp else {
        return Err(Thrown::error(
            "ValueError",
            "FTP\\Connection is already closed",
        ));
    };
    let mut op = Op::new(host, fname, ftp);
    let v = f(&mut op)?;
    op.finish(v)
}

/// The function's result, with the server's text as the warning when it
/// failed.
fn checked(op: &mut Op, ok: bool) -> Result<Value, Thrown> {
    if !ok {
        op.warn_inbuf();
    }
    Ok(Value::Bool(ok))
}

fn checked_str(op: &mut Op, s: Option<Vec<u8>>) -> Result<Value, Thrown> {
    match s {
        Some(s) => Ok(Value::str(s)),
        None => checked(op, false),
    }
}

/// XTYPE
fn xtype(fname: &str, mode: i64) -> Result<(), Thrown> {
    if mode != FTPTYPE_ASCII && mode != FTPTYPE_IMAGE {
        return Err(zpp::value_error(
            fname,
            4,
            "mode",
            "must be either FTP_ASCII or FTP_BINARY",
        ));
    }
    Ok(())
}

fn in_progress(op: &Op) -> Result<(), Thrown> {
    if op.ftp.in_use.get() {
        return Err(Thrown::error(
            "Error",
            "Cannot start a transfer while another transfer is in progress",
        ));
    }
    Ok(())
}

/// Opens a FTP stream
fn connect(
    host: &mut dyn Host,
    fname: &str,
    args: &[Value],
    use_ssl: bool,
) -> Result<Value, Thrown> {
    let timeout_sec = long(args, 2, FTP_DEFAULT_TIMEOUT);
    if timeout_sec <= 0 {
        return Err(zpp::value_error(
            fname,
            3,
            "timeout",
            "must be greater than 0",
        ));
    }
    if timeout_sec >= PHP_FTP_TIMEOUT_SEC_MAX {
        let msg = format!("must be less than {PHP_FTP_TIMEOUT_SEC_MAX}");
        return Err(zpp::value_error(fname, 3, "timeout", &msg));
    }
    let name = string(args, 0);
    let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
    let Some(ftp) = ftp::open(host, fname, name, long(args, 1, 0), timeout_sec, use_ssl)? else {
        return Ok(Value::Bool(false));
    };
    let v = host
        .instantiate(b"FTP\\Connection", Vec::new())
        .expect("the prelude declares FTP\\Connection");
    let h = object_handlers::object_of(&v).expect("an object");
    object_handlers::set_payload(
        &h,
        Rc::new(Slot {
            ftp: RefCell::new(Some(ftp)),
        }),
    );
    Ok(v)
}

fn ftp_connect(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    connect(host, "ftp_connect", args, false)
}

fn ftp_ssl_connect(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    connect(host, "ftp_ssl_connect", args, true)
}

fn ftp_login(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_login", args, |op| {
        let ok = op.login(&string(args, 1), &string(args, 2));
        checked(op, ok)
    })
}

fn ftp_pwd(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_pwd", args, |op| {
        let s = op.pwd();
        checked_str(op, s)
    })
}

fn ftp_cdup(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_cdup", args, |op| {
        let ok = op.cdup();
        checked(op, ok)
    })
}

fn ftp_chdir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_chdir", args, |op| {
        let ok = op.chdir(&string(args, 1));
        checked(op, ok)
    })
}

fn ftp_exec(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_exec", args, |op| {
        let ok = op.exec(&string(args, 1));
        checked(op, ok)
    })
}

fn ftp_raw(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_raw", args, |op| Ok(op.raw(&string(args, 1))))
}

fn ftp_mkdir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_mkdir", args, |op| {
        let s = op.mkdir(&string(args, 1));
        checked_str(op, s)
    })
}

fn ftp_rmdir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_rmdir", args, |op| {
        let ok = op.rmdir(&string(args, 1));
        checked(op, ok)
    })
}

fn ftp_chmod(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let mode = long(args, 1, 0);
    let filename = file::path_param(args, 2, "ftp_chmod", "filename")?;
    with(host, "ftp_chmod", args, |op| {
        if !op.chmod(mode as i32, &filename) {
            return checked(op, false);
        }
        Ok(Value::Int(mode))
    })
}

fn ftp_alloc(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_alloc", args, |op| {
        let (ok, response) = op.alloc(long(args, 1, 0));
        if let Some(r) = response {
            zpp::try_assign_ref(op.host, args, 2, Value::str(r))?;
        }
        Ok(Value::Bool(ok))
    })
}

fn list(lines: Option<Vec<Vec<u8>>>) -> Value {
    let Some(lines) = lines else {
        return Value::Bool(false);
    };
    let mut out = PhpArray::new();
    for l in lines {
        out.push(Value::str(l));
    }
    Value::Array(out)
}

fn ftp_nlist(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let dir = file::path_param(args, 1, "ftp_nlist", "directory")?;
    with(host, "ftp_nlist", args, |op| {
        Ok(list(op.genlist(b"NLST", &dir)))
    })
}

fn ftp_rawlist(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_rawlist", args, |op| {
        let cmd: &[u8] = if conv::to_bool(&arg(args, 2)) {
            b"LIST -R"
        } else {
            b"LIST"
        };
        Ok(list(op.genlist(cmd, &string(args, 1))))
    })
}

fn ftp_mlsd(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_mlsd", args, |op| {
        let Some(lines) = op.genlist(b"MLSD", &string(args, 1)) else {
            return Ok(Value::Bool(false));
        };
        let mut out = PhpArray::new();
        for l in lines {
            if let Some(entry) = op.mlsd_parse_line(&l) {
                out.push(Value::Array(entry));
            }
        }
        Ok(Value::Array(out))
    })
}

fn ftp_systype(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_systype", args, |op| {
        let s = op.syst();
        checked_str(op, s)
    })
}

/// Where a download goes on: the position to ask for, once `stream` is
/// there.
fn resume_get(op: &mut Op, stream: &Value, resumepos: i64) -> Result<i64, Thrown> {
    if resumepos != PHP_FTP_AUTORESUME {
        file::stream_seek(op.host, op.fname, stream, resumepos, libc::SEEK_SET)?;
        return Ok(resumepos);
    }
    // if autoresume is wanted seek to end
    file::stream_seek(op.host, op.fname, stream, 0, libc::SEEK_END)?;
    Ok(op.host.stream_tell(stream).unwrap_or(0))
}

/// Where an upload goes on, with `stream` there.
fn resume_put(op: &mut Op, stream: &Value, remote: &[u8], startpos: i64) -> Result<i64, Thrown> {
    if !op.ftp.autoseek.get() {
        // ignore autoresume if autoseek is switched off
        return Ok(if startpos == PHP_FTP_AUTORESUME {
            0
        } else {
            startpos
        });
    }
    let mut pos = startpos;
    if pos == PHP_FTP_AUTORESUME {
        // if autoresume is wanted ask for remote size
        pos = op.size(remote).max(0);
    }
    if pos != 0 {
        file::stream_seek(op.host, op.fname, stream, pos, libc::SEEK_SET)?;
    }
    Ok(pos)
}

/// The position a download starts at: `ignore autoresume if autoseek is
/// switched off`.
fn start_pos(op: &Op, pos: i64) -> i64 {
    if !op.ftp.autoseek.get() && pos == PHP_FTP_AUTORESUME {
        0
    } else {
        pos
    }
}

/// ftp_fget and ftp_nb_fget
fn fget(host: &mut dyn Host, fname: &str, args: &[Value], nb: bool) -> Result<Value, Thrown> {
    let (stream, _) = file::stream_param(host, args, 1, fname, "stream")?;
    let remote = string(args, 2);
    let mode = long(args, 3, FTPTYPE_IMAGE);
    with(host, fname, args, |op| {
        xtype(fname, mode)?;
        let mut pos = start_pos(op, long(args, 4, 0));
        if op.ftp.autoseek.get() && pos != 0 {
            pos = resume_get(op, &stream, pos)?;
        }
        if !nb {
            let ok = op.get(&stream, &remote, mode, pos);
            return checked(op, ok);
        }
        in_progress(op)?;
        op.ftp.direction.set(false); // recv
        op.ftp.closestream.set(false); // do not close
        let ret = op.nb_get(&stream, &remote, mode, pos);
        if ret == PHP_FTP_FAILED {
            op.warn_inbuf();
        }
        Ok(Value::Int(ret))
    })
}

fn ftp_fget(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    fget(host, "ftp_fget", args, false)
}

fn ftp_nb_fget(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    fget(host, "ftp_nb_fget", args, true)
}

fn ftp_pasv(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_pasv", args, |op| {
        Ok(Value::Bool(op.pasv(conv::to_bool(&arg(args, 1)))))
    })
}

/// php_stream_open_wrapper(path, mode, REPORT_ERRORS, NULL)
fn open_wrapper(op: &mut Op, path: &[u8], mode: &[u8]) -> Result<Option<Value>, Thrown> {
    if path.is_empty() {
        return Err(Thrown::error("ValueError", "Path must not be empty"));
    }
    file::open_stream(op.host, op.fname, path, mode, &NO_CONTEXT, false)
}

/// ftp_get and ftp_nb_get
fn get(host: &mut dyn Host, fname: &str, args: &[Value], nb: bool) -> Result<Value, Thrown> {
    let (local, remote) = if nb {
        // ("s": C reads the local name up to a NUL)
        (c_text(&string(args, 1)).to_vec(), string(args, 2))
    } else {
        (
            file::path_param(args, 1, fname, "local_filename")?,
            file::path_param(args, 2, fname, "remote_filename")?,
        )
    };
    let mode = long(args, 3, FTPTYPE_IMAGE);
    with(host, fname, args, |op| {
        if nb {
            in_progress(op)?;
        }
        xtype(fname, mode)?;
        let mut pos = start_pos(op, long(args, 4, 0));
        let ascii = mode == FTPTYPE_ASCII;
        let (rw, w): (&[u8], &[u8]) = if ascii {
            (b"rt+", b"wt")
        } else {
            (b"rb+", b"wb")
        };
        let resume = op.ftp.autoseek.get() && pos != 0;
        let mut out = None;
        if resume {
            out = open_wrapper(op, &local, rw)?;
        }
        if out.is_none() {
            out = open_wrapper(op, &local, w)?;
        }
        let Some(out) = out else {
            op.warn([b"Error opening ".as_slice(), c_text(&local)].concat());
            return Ok(Value::Bool(false));
        };
        if resume {
            pos = resume_get(op, &out, pos)?;
        }
        if nb {
            op.ftp.direction.set(false); // recv
            op.ftp.closestream.set(true); // do close
        }
        let ret = if nb {
            op.nb_get(&out, &remote, mode, pos)
        } else {
            op.get(&out, &remote, mode, pos) as i64
        };
        // (PHP_FTP_FAILED is false, PHP_FTP_FINISHED true)
        if ret != PHP_FTP_MOREDATA {
            op.ftp.stream.take();
            op.host.stream_close(&out);
        }
        if ret == PHP_FTP_FAILED {
            let path = crate::zend::virtual_cwd::expand_filepath(&local);
            unlink(&path);
            op.warn_inbuf();
        }
        Ok(if nb {
            Value::Int(ret)
        } else {
            Value::Bool(ret == PHP_FTP_FINISHED)
        })
    })
}

fn c_text(s: &[u8]) -> &[u8] {
    &s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())]
}

/// VCWD_UNLINK
fn unlink(path: &[u8]) {
    use std::os::unix::ffi::OsStrExt;
    let _ = std::fs::remove_file(std::ffi::OsStr::from_bytes(path));
}

fn ftp_get(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    get(host, "ftp_get", args, false)
}

fn ftp_nb_get(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    get(host, "ftp_nb_get", args, true)
}

/// Continues to retrieve or send a file in non-blocking mode
fn ftp_nb_continue(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_nb_continue", args, |op| {
        if !op.ftp.nb.get() {
            op.warn("No non-blocking transfer to continue");
            return Ok(Value::Int(PHP_FTP_FAILED));
        }
        let ret = if op.ftp.direction.get() {
            op.nb_continue_write()
        } else {
            op.nb_continue_read()
        };
        if ret != PHP_FTP_MOREDATA && op.ftp.closestream.get() {
            let stream = op.ftp.stream.take();
            if let Some(s) = stream {
                op.host.stream_close(&s);
            }
        }
        if ret == PHP_FTP_FAILED {
            let text = op.ftp.inbuf();
            op.warn(text);
        }
        Ok(Value::Int(ret))
    })
}

/// ftp_fput and ftp_nb_fput
fn fput(host: &mut dyn Host, fname: &str, args: &[Value], nb: bool) -> Result<Value, Thrown> {
    let remote = string(args, 1);
    let (stream, _) = file::stream_param(host, args, 2, fname, "stream")?;
    let mode = long(args, 3, FTPTYPE_IMAGE);
    with(host, fname, args, |op| {
        xtype(fname, mode)?;
        let pos = resume_put(op, &stream, &remote, long(args, 4, 0))?;
        if !nb {
            let ok = op.put(b"STOR", &remote, &stream, mode, pos);
            return checked(op, ok);
        }
        in_progress(op)?;
        op.ftp.direction.set(true); // send
        op.ftp.closestream.set(false); // do not close
        let ret = op.nb_put(&remote, &stream, mode, pos);
        if ret == PHP_FTP_FAILED {
            op.warn_inbuf();
        }
        Ok(Value::Int(ret))
    })
}

fn ftp_fput(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    fput(host, "ftp_fput", args, false)
}

fn ftp_nb_fput(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    fput(host, "ftp_nb_fput", args, true)
}

#[derive(Clone, Copy, PartialEq)]
enum Put {
    Store,
    Append,
    Nb,
}

/// ftp_put, ftp_append and ftp_nb_put
fn put(host: &mut dyn Host, fname: &str, args: &[Value], how: Put) -> Result<Value, Thrown> {
    let remote = file::path_param(args, 1, fname, "remote_filename")?;
    let local = file::path_param(args, 2, fname, "local_filename")?;
    let mode = long(args, 3, FTPTYPE_IMAGE);
    with(host, fname, args, |op| {
        xtype(fname, mode)?;
        let m: &[u8] = if mode == FTPTYPE_ASCII { b"rt" } else { b"rb" };
        let Some(stream) = open_wrapper(op, &local, m)? else {
            return Ok(Value::Bool(false));
        };
        let mut pos = 0;
        if how != Put::Append {
            pos = resume_put(op, &stream, &remote, long(args, 4, 0))?;
        }
        if how == Put::Nb {
            if let Err(t) = in_progress(op) {
                op.host.stream_close(&stream);
                return Err(t);
            }
            op.ftp.direction.set(true); // send
            op.ftp.closestream.set(true); // do close
            let ret = op.nb_put(&remote, &stream, mode, pos);
            if ret != PHP_FTP_MOREDATA {
                op.ftp.stream.take();
                op.host.stream_close(&stream);
            }
            if ret == PHP_FTP_FAILED {
                let text = op.ftp.inbuf();
                op.warn(text);
            }
            return Ok(Value::Int(ret));
        }
        let cmd: &[u8] = if how == Put::Append { b"APPE" } else { b"STOR" };
        let ok = op.put(cmd, &remote, &stream, mode, pos);
        op.host.stream_close(&stream);
        checked(op, ok)
    })
}

fn ftp_put(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    put(host, "ftp_put", args, Put::Store)
}

fn ftp_append(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    put(host, "ftp_append", args, Put::Append)
}

fn ftp_nb_put(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    put(host, "ftp_nb_put", args, Put::Nb)
}

fn ftp_size(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let filename = file::path_param(args, 1, "ftp_size", "filename")?;
    with(host, "ftp_size", args, |op| {
        Ok(Value::Int(op.size(&filename)))
    })
}

fn ftp_mdtm(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let filename = file::path_param(args, 1, "ftp_mdtm", "filename")?;
    with(host, "ftp_mdtm", args, |op| {
        Ok(Value::Int(op.mdtm(&filename)))
    })
}

fn ftp_rename(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_rename", args, |op| {
        let ok = op.rename(&string(args, 1), &string(args, 2));
        checked(op, ok)
    })
}

fn ftp_delete(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_delete", args, |op| {
        let ok = op.delete(&string(args, 1));
        checked(op, ok)
    })
}

fn ftp_site(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    with(host, "ftp_site", args, |op| {
        let ok = op.site(&string(args, 1));
        checked(op, ok)
    })
}

/// Closes the FTP stream (ftp_quit() is an alias, which php's messages do
/// not name).
fn ftp_close(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(slot) = object_handlers::payload::<Slot>(&arg(args, 0)) else {
        return Ok(Value::Bool(true));
    };
    let Some(ftp) = slot.ftp.borrow().clone() else {
        return Ok(Value::Bool(true));
    };
    if ftp.in_use.get() {
        return Err(Thrown::error(
            "Error",
            "Cannot close FTP\\Connection while a transfer is in progress",
        ));
    }
    let mut op = Op::new(host, "ftp_close", ftp);
    let success = op.quit();
    op.close();
    slot.ftp.take();
    op.finish(Value::Bool(success))
}

/// Sets an FTP option
fn ftp_set_option(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "ftp_set_option";
    let value = arg(args, 2);
    with(host, fname, args, |op| {
        let type_error = |op: &Op, what: &str| {
            Thrown::type_error(format!(
                "{fname}(): Argument #3 ($value) must be of type {what} option, {} given",
                zpp::zval_value_name(op.host, &value)
            ))
        };
        let slot = match long(args, 1, 0) {
            PHP_FTP_OPT_TIMEOUT_SEC => {
                let Value::Int(n) = value else {
                    return Err(type_error(op, "int for the FTP_TIMEOUT_SEC"));
                };
                let refused = |msg: &str| {
                    let msg = format!("{msg} for the FTP_TIMEOUT_SEC option");
                    Err(zpp::value_error(fname, 3, "value", &msg))
                };
                if n <= 0 {
                    return refused("must be greater than 0");
                }
                if n >= PHP_FTP_TIMEOUT_SEC_MAX {
                    return refused(&format!("must be less than {PHP_FTP_TIMEOUT_SEC_MAX}"));
                }
                op.ftp.timeout_sec.set(n);
                return Ok(Value::Bool(true));
            }
            PHP_FTP_OPT_AUTOSEEK => ("FTP_AUTOSEEK", &op.ftp.autoseek),
            PHP_FTP_OPT_USEPASVADDRESS => ("FTP_USEPASVADDRESS", &op.ftp.usepasvaddress),
            _ => return Err(unknown_option(fname)),
        };
        let Value::Bool(b) = value else {
            return Err(type_error(op, &format!("bool for the {}", slot.0)));
        };
        slot.1.set(b);
        Ok(Value::Bool(true))
    })
}

fn unknown_option(fname: &str) -> Thrown {
    let msg = "must be one of FTP_TIMEOUT_SEC, FTP_AUTOSEEK, or FTP_USEPASVADDRESS";
    zpp::value_error(fname, 2, "option", msg)
}

/// Gets an FTP option
fn ftp_get_option(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "ftp_get_option";
    with(host, fname, args, |op| {
        Ok(match long(args, 1, 0) {
            PHP_FTP_OPT_TIMEOUT_SEC => Value::Int(op.ftp.timeout_sec.get()),
            PHP_FTP_OPT_AUTOSEEK => Value::Bool(op.ftp.autoseek.get()),
            PHP_FTP_OPT_USEPASVADDRESS => Value::Bool(op.ftp.usepasvaddress.get()),
            _ => return Err(unknown_option(fname)),
        })
    })
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("ftp_connect", ftp_connect),
            ("ftp_ssl_connect", ftp_ssl_connect),
            ("ftp_login", ftp_login),
            ("ftp_pwd", ftp_pwd),
            ("ftp_cdup", ftp_cdup),
            ("ftp_chdir", ftp_chdir),
            ("ftp_exec", ftp_exec),
            ("ftp_raw", ftp_raw),
            ("ftp_mkdir", ftp_mkdir),
            ("ftp_rmdir", ftp_rmdir),
            ("ftp_chmod", ftp_chmod),
            ("ftp_alloc", ftp_alloc),
            ("ftp_nlist", ftp_nlist),
            ("ftp_rawlist", ftp_rawlist),
            ("ftp_mlsd", ftp_mlsd),
            ("ftp_systype", ftp_systype),
            ("ftp_fget", ftp_fget),
            ("ftp_nb_fget", ftp_nb_fget),
            ("ftp_pasv", ftp_pasv),
            ("ftp_get", ftp_get),
            ("ftp_nb_get", ftp_nb_get),
            ("ftp_nb_continue", ftp_nb_continue),
            ("ftp_fput", ftp_fput),
            ("ftp_nb_fput", ftp_nb_fput),
            ("ftp_put", ftp_put),
            ("ftp_append", ftp_append),
            ("ftp_nb_put", ftp_nb_put),
            ("ftp_size", ftp_size),
            ("ftp_mdtm", ftp_mdtm),
            ("ftp_rename", ftp_rename),
            ("ftp_delete", ftp_delete),
            ("ftp_site", ftp_site),
            ("ftp_close", ftp_close),
            ("ftp_quit", ftp_close),
            ("ftp_set_option", ftp_set_option),
            ("ftp_get_option", ftp_get_option),
        ],
    );
}

pub fn constants() -> Vec<(&'static str, Value)> {
    let i = Value::Int;
    vec![
        ("FTP_ASCII", i(FTPTYPE_ASCII)),
        ("FTP_TEXT", i(FTPTYPE_ASCII)),
        ("FTP_BINARY", i(FTPTYPE_IMAGE)),
        ("FTP_IMAGE", i(FTPTYPE_IMAGE)),
        ("FTP_AUTORESUME", i(PHP_FTP_AUTORESUME)),
        ("FTP_TIMEOUT_SEC", i(PHP_FTP_OPT_TIMEOUT_SEC)),
        ("FTP_AUTOSEEK", i(PHP_FTP_OPT_AUTOSEEK)),
        ("FTP_USEPASVADDRESS", i(PHP_FTP_OPT_USEPASVADDRESS)),
        ("FTP_FAILED", i(PHP_FTP_FAILED)),
        ("FTP_FINISHED", i(PHP_FTP_FINISHED)),
        ("FTP_MOREDATA", i(PHP_FTP_MOREDATA)),
    ]
}
