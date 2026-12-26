//! ext/standard/dir.c: directory streams (the `opendir` family and the
//! `Directory` class), `scandir`, `glob`, `getcwd` and `chdir`.

use rhp_values::ops::deref;
use rhp_values::{PhpArray, Value};

use crate::ext::standard::file::{int_arg, path_param, str_arg, touch_ctx};
use crate::main::php_glob::{php_glob, GLOB_AVAILABLE, GLOB_NOMATCH, GLOB_ONLYDIR};
use crate::main::streams::stream_errors::{self, Code, StreamError, NO_WRAPPER};
use crate::{Host, StreamKind, Thrown};

// --- directory streams -------------------------------------------------------

fn do_opendir(
    host: &mut dyn Host,
    args: &[Value],
    fname: &str,
) -> Result<Option<(Vec<u8>, Value)>, Thrown> {
    let path = path_param(args, 0, fname, "directory")?;
    touch_ctx(host, args, 1);
    // _php_stream_opendir returns at once for an empty path
    if path.is_empty() {
        return Ok(None);
    }
    let ctx = match args.get(1).map(deref) {
        Some(v @ Value::Resource(_)) => v,
        _ => host.default_stream_context(),
    };
    Ok(match open_dir(host, fname, &path, Some(&ctx))? {
        None => None,
        Some(Opened::User(s)) => {
            // _php_stream_opendir leaves orig_path unset (no "uri" in the meta data)
            let h = host.user_stream_insert(s, Some(ctx));
            Some((path, h))
        }
        Some(Opened::Entries(names)) => host.dir_open(&path, names).map(|h| (path, h)),
    })
}

/// A directory stream that opened.
enum Opened {
    User(Box<crate::main::streams::userspace::UserStream>),
    Entries(Vec<Vec<u8>>),
}

/// `php_stream_opendir(path, REPORT_ERRORS, ctx)` from builtin `fname`:
/// `None` after the warnings of a failed open.
fn open_dir(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
    ctx: Option<&Value>,
) -> Result<Option<Opened>, Thrown> {
    use crate::main::streams::{self, Located};
    streams::clear_errno();
    if let Some((w, p)) = streams::userspace::locate(host, path) {
        let opened = streams::userspace::opendir(host, &w, &p, 0, ctx);
        if opened.is_none() {
            // php_stream_display_wrapper_errors: nothing once one was thrown
            let reason = streams::take_wrapper_error().unwrap_or_else(|| FAILED.into());
            if !host.has_pending_throw() {
                failed(host, fname, Code::OpenFailed, "user-space", Some(&reason))?;
            }
        }
        return Ok(opened.map(Opened::User));
    }
    let entries = match crate::locate_url(host, fname, path)? {
        Located::RemoteHost => {
            let msg = [b"Remote host file access not supported, ", path].concat();
            crate::warn(host, fname, &msg)?;
            failed(host, fname, Code::OpenFailed, NO_WRAPPER, None)?;
            return Ok(None);
        }
        Located::Wrapper(url) => {
            let is_url = matches!(
                streams::split_scheme(&url).0,
                b"http" | b"https" | b"ftp" | b"ftps"
            ) || streams::is_data_url(&url);
            if is_url && !streams::userspace::ini_on(host, b"allow_url_fopen") {
                let n = path.iter().position(|&b| b == b':').unwrap_or(0);
                let off =
                    b":// wrapper is disabled in the server configuration by allow_url_fopen=0";
                crate::warn(host, fname, &[&path[..n], off].concat())?;
                failed(host, fname, Code::OpenFailed, NO_WRAPPER, None)?;
                return Ok(None);
            }
            if crate::ext::standard::ftp_fopen_wrapper::is_ftp(&url) {
                let ctx = ctx.cloned().unwrap_or(Value::Null);
                let r = crate::ext::standard::ftp_fopen_wrapper::opendir(host, fname, &url, &ctx)?;
                return Ok(r.map(Opened::Entries));
            }
            let label = stream_errors::wrapper_label(host, &url);
            if !matches!(streams::split_scheme(&url).0, b"glob" | b"phar") {
                let why = Some(&b"not implemented"[..]);
                failed(host, fname, Code::NoOpener, label, why)?;
                return Ok(None);
            }
            streams::take_wrapper_error();
            let entries = host.stream_opendir(&url);
            if entries.is_none() {
                let reason = streams::take_wrapper_error().unwrap_or_else(|| FAILED.into());
                failed(host, fname, Code::OpenFailed, label, Some(&reason))?;
            }
            entries
        }
        located => {
            let unknown = matches!(located, Located::Unknown(_));
            let local = if unknown {
                path
            } else {
                streams::file_path(path)
            };
            let entries = if !crate::main::fopen_wrappers::check(host, fname, local, true)? {
                None
            } else if unknown {
                streams::sys_readdir(path)
            } else {
                host.stream_opendir(path)
            };
            if entries.is_none() {
                let reason = streams::last_strerror();
                failed(
                    host,
                    fname,
                    Code::OpenFailed,
                    "plainfile",
                    Some(reason.as_bytes()),
                )?;
            }
            entries
        }
    };
    Ok(entries.map(Opened::Entries))
}

/// `php_stream_opendir(path, REPORT_ERRORS)` of a directory that is not
/// read (mysqlnd's local_infile_directory): whether it opens.
pub(crate) fn can_open(host: &mut dyn Host, fname: &str, path: &[u8]) -> Result<bool, Thrown> {
    let Some(opened) = open_dir(host, fname, path, None)? else {
        return Ok(false);
    };
    // The stream was a resource.
    host.consume_resource_ids(1);
    if let Opened::User(mut s) = opened {
        s.close(host);
    }
    Ok(true)
}

/// What a wrapper that logged nothing leaves as the reason.
const FAILED: &str = "operation failed";

/// "Failed to open directory", with the reason if there is one.
fn failed(
    host: &mut dyn Host,
    fname: &str,
    code: Code,
    wrapper: &'static str,
    reason: Option<&[u8]>,
) -> Result<(), Thrown> {
    let msg = match reason {
        Some(r) => [b"Failed to open directory: ", r].concat(),
        None => "Failed to open directory".into(),
    };
    stream_errors::add(host, fname, StreamError::warning(code, wrapper, msg))
}

fn fn_opendir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(do_opendir(host, args, "opendir")?
        .map(|(_, h)| h)
        .unwrap_or(Value::Bool(false)))
}

fn fn_dir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some((path, h)) = do_opendir(host, args, "dir")? else {
        return Ok(Value::Bool(false));
    };
    Ok(host
        .instantiate(
            b"Directory",
            vec![
                (b"path".to_vec(), Value::str(path)),
                (b"handle".to_vec(), h),
            ],
        )
        .unwrap_or(Value::Bool(false)))
}

/// Resolve the `?resource $dir_handle` argument of readdir/rewinddir/closedir.
fn dir_param(host: &mut dyn Host, args: &[Value], fname: &str) -> Result<Value, Thrown> {
    let v = args.first().map(deref).unwrap_or(Value::Null);
    let v = match v {
        Value::Null => {
            crate::deprecated(
                host,
                fname,
                "Passing null is deprecated, instead the last opened directory stream should be provided",
            )?;
            match host.last_dir() {
                Some(d) => d,
                None => return Err(Thrown::type_error("No resource supplied")),
            }
        }
        Value::Resource(_) => v,
        other => {
            return Err(Thrown::type_error(format!(
                "{fname}(): Argument #1 ($dir_handle) must be of type resource or null, {} given",
                crate::zend::zpp::zval_value_name(host, &other)
            )))
        }
    };
    match host.stream_kind(&v) {
        Some(StreamKind::Dir) => Ok(v),
        Some(_) => Err(Thrown::type_error(format!(
            "{fname}(): Argument #1 ($dir_handle) must be a valid Directory resource"
        ))),
        None => Err(Thrown::type_error(format!(
            "{fname}(): Argument #1 ($dir_handle) must be an open stream resource"
        ))),
    }
}

fn fn_readdir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = dir_param(host, args, "readdir")?;
    Ok(host
        .dir_read(&h)
        .map(Value::str)
        .unwrap_or(Value::Bool(false)))
}

fn fn_rewinddir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = dir_param(host, args, "rewinddir")?;
    host.dir_rewind(&h);
    Ok(Value::Null)
}

fn fn_closedir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = dir_param(host, args, "closedir")?;
    host.stream_close(&h);
    Ok(Value::Null)
}

/// `__directory_handle($dir)`: the Directory's handle, null while it is
/// uninitialized (php reads the property slot without the typed-property
/// check, so the op reports an altered stream).
fn fn_directory_handle(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let d = args.first().map(deref).unwrap_or(Value::Null);
    Ok(host
        .object_prop(&d, b"handle")
        .map(|v| deref(&v))
        .unwrap_or(Value::Null))
}

/// `__directory_op($handle, $op)` — backs `Directory::read/rewind/close`.
fn fn_directory_op(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = args.first().map(deref).unwrap_or(Value::Null);
    let op = str_arg(args, 1);
    let opname = String::from_utf8_lossy(&op).into_owned();
    if !matches!(h, Value::Resource(_)) {
        return Err(Thrown::error(
            "Error",
            "Internal directory stream has been altered",
        ));
    }
    match host.stream_kind(&h) {
        Some(StreamKind::Dir) => {}
        // another stream set through the ArrayObject hack
        Some(_) => {
            return Err(Thrown::error(
                "Error",
                "Internal directory stream has been altered",
            ))
        }
        None => {
            return Err(Thrown::type_error(format!(
                "Directory::{opname}(): cannot use Directory resource after it has been closed"
            )))
        }
    }
    match op.as_bytes() {
        b"read" => Ok(host
            .dir_read(&h)
            .map(Value::str)
            .unwrap_or(Value::Bool(false))),
        b"rewind" => {
            host.dir_rewind(&h);
            Ok(Value::Null)
        }
        _ => {
            host.stream_close(&h);
            Ok(Value::Null)
        }
    }
}

pub const PRELUDE_PHP: &str = include_str!("dir/prelude.php");

/// dir.c's `DIRECTORY_SEPARATOR` and `PATH_SEPARATOR`.
pub(crate) fn constants() -> Vec<(&'static str, Value)> {
    vec![
        ("DIRECTORY_SEPARATOR", Value::str("/")),
        ("PATH_SEPARATOR", Value::str(":")),
    ]
}

fn fn_scandir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = path_param(args, 0, "scandir", "directory")?;
    if path.is_empty() {
        return Err(Thrown::error(
            "ValueError",
            "scandir(): Argument #1 ($directory) must not be empty",
        ));
    }
    let flags = int_arg(args, 1, 0);
    if !(0..=2).contains(&flags) {
        return Err(crate::zend::zpp::value_error(
            "scandir",
            2,
            "sorting_order",
            "must be one of the SCANDIR_SORT_ASCENDING, SCANDIR_SORT_DESCENDING, or SCANDIR_SORT_NONE constants",
        ));
    }
    // scandir takes a context only when one is given
    let ctx = match args.get(2).map(deref) {
        Some(v @ Value::Resource(_)) => Some(v),
        _ => None,
    };
    let Some(mut names) = scandir_names(host, "scandir", &path, ctx)? else {
        return Ok(Value::Bool(false));
    };
    if flags == 0 {
        names.sort();
    } else if flags != 2 {
        names.sort_by(|a, b| b.cmp(a));
    }
    let mut a = PhpArray::new();
    for n in names {
        a.push(Value::str(n));
    }
    Ok(Value::Array(a))
}

/// The entries of directory `path`, for `fname` ([`fn_scandir`] or an SPL
/// iterator's constructor); `None` after the warnings of a failed open.
pub(crate) fn scandir_names(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
    ctx: Option<Value>,
) -> Result<Option<Vec<Vec<u8>>>, Thrown> {
    let opened = open_dir(host, fname, path, ctx.as_ref());
    let (opened, thrown) = match opened {
        Ok(o) => (o, None),
        // (the last warning comes before the exception)
        Err(t) => (None, Some(t)),
    };
    let names = match opened {
        Some(Opened::User(mut s)) => {
            let mut names = Vec::new();
            while let Some(n) = s.readdir(host) {
                names.push(n);
            }
            s.close(host);
            names
        }
        Some(Opened::Entries(names)) => names,
        None => {
            // php prints errno as it is. Where no system call of the open
            // set it, that is what one before it left: in php-cli the ENOENT
            // of its search for a php.ini.
            let e = crate::main::streams::last_errno().unwrap_or(libc::ENOENT);
            let text = crate::main::streams::strerror(e);
            // (with an exception thrown, a user error handler is not called)
            let handled =
                thrown.is_some() && host.user_error_handler_mask() & crate::E_WARNING != 0;
            let warned = if handled {
                Ok(())
            } else {
                crate::warn(host, fname, &format!("(errno {e}): {text}"))
            };
            return match thrown {
                Some(t) => Err(t),
                None => warned.map(|_| None),
            };
        }
    };
    host.consume_resource_ids(1);
    Ok(Some(names))
}

fn fn_glob(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let pattern = path_param(args, 0, "glob", "pattern")?;
    let flags = int_arg(args, 1, 0);
    if pattern.len() >= 1024 {
        return Ok(Value::Bool(false));
    }
    if (GLOB_AVAILABLE & flags) != flags {
        return Ok(Value::Bool(false));
    }
    let (ret, paths) = php_glob(&pattern, flags);
    if ret != 0 && ret != GLOB_NOMATCH {
        return Ok(Value::Bool(false));
    }
    let mut a = PhpArray::new();
    let ob = crate::main::fopen_wrappers::active();
    let mut basedir_limit = false;
    for p in paths {
        if ob && !crate::main::fopen_wrappers::check(host, "glob", &p, false)? {
            basedir_limit = true;
            continue;
        }
        if flags & GLOB_ONLYDIR != 0 {
            match crate::main::streams::sys_stat(&p, false) {
                Some(s) if s.is_dir => {}
                _ => continue,
            }
        }
        a.push(Value::str(p));
    }
    if basedir_limit && a.is_empty() {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Array(a))
}

fn fn_getcwd(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(crate::zend::virtual_cwd::current_dir().map_or(Value::Bool(false), Value::str))
}

/// `chdir()`: the request's working directory (see [`crate::zend::virtual_cwd`]).
fn fn_chdir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let dir = crate::zend::zpp::path_param(host, args, 0, "chdir", "directory")?;
    if !crate::main::fopen_wrappers::check(host, "chdir", &dir, true)? {
        return Ok(Value::Bool(false));
    }
    match crate::zend::virtual_cwd::chdir(&dir) {
        Ok(()) => Ok(Value::Bool(true)),
        Err(e) => {
            let msg = format!("{} (errno {e})", crate::main::streams::strerror(e));
            crate::warn(host, "chdir", &msg)?;
            Ok(Value::Bool(false))
        }
    }
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("opendir", fn_opendir),
            ("dir", fn_dir),
            ("readdir", fn_readdir),
            ("rewinddir", fn_rewinddir),
            ("closedir", fn_closedir),
            ("scandir", fn_scandir),
            ("glob", fn_glob),
            ("getcwd", fn_getcwd),
            ("chdir", fn_chdir),
        ],
    );
    crate::register_helpers(
        m,
        &[
            ("__directory_op", fn_directory_op, 2, Some(2)),
            ("__directory_handle", fn_directory_handle, 1, Some(1)),
        ],
    );
}
