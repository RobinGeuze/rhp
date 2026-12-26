//! session.upload_progress: `php_session_rfc1867_callback` of session.c.
//! While a multipart body is parsed (before RINIT), the state of its
//! uploads is written to the session the form names.

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, PhpArray, PhpStr, Value};

use super::{
    c_atol, c_str, delete_session_var, ensure_init, ini, ini_bool, ps, reset_globals, session_call,
    session_flush, session_initialize, session_name, session_vars, use_cookies, use_only_cookies,
    ACTIVE,
};
use crate::main::rfc1867::Event;
use crate::{Host, Thrown};

/// `php_session_rfc1867_progress`.
pub struct Progress {
    /// What treat_data() finds of the request's own cookies and query.
    cookie: PhpArray,
    get: PhpArray,
    /// sapi_get_request_time().
    request_time: i64,
    sid: Option<Vec<u8>>,
    key: Option<Vec<u8>>,
    update_step: i64,
    next_update: i64,
    next_update_time: f64,
    cancel_upload: bool,
    /// `$_SESSION` holds a reference to `data`.
    stored: bool,
    content_length: i64,
    data: Option<Data>,
}

/// The array the session gets; each file has one of its own.
struct Data {
    bytes_processed: i64,
    done: bool,
    files: Vec<File>,
}

struct File {
    field_name: Vec<u8>,
    name: Vec<u8>,
    tmp_name: Option<Vec<u8>>,
    error: i64,
    done: bool,
    start_time: i64,
    bytes_processed: i64,
}

fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

fn assoc<const N: usize>(entries: [(&str, Value); N]) -> Value {
    let mut a = PhpArray::new();
    for (k, v) in entries {
        a.insert(ArrayKey::from_bytes(k.as_bytes()), v);
    }
    Value::Array(a)
}

/// `Z_TYPE(progress->sid) && progress->key.s`.
fn tracked(p: &Progress) -> bool {
    p.sid.is_some() && p.key.is_some()
}

impl Progress {
    /// The hook for this request's multipart body, when upload progress is
    /// on. `cookie` and `get`: the request's, parsed.
    pub fn new(cookie: PhpArray, get: PhpArray, request_time: i64) -> Progress {
        Progress {
            cookie,
            get,
            request_time,
            sid: None,
            key: None,
            update_step: 0,
            next_update: 0,
            next_update_time: 0.0,
            cancel_upload: false,
            stored: false,
            content_length: 0,
            data: None,
        }
    }

    /// `PS(rfc1867_enabled)`.
    pub fn enabled() -> bool {
        crate::main::ini::module_loaded("session") && ini_bool(b"session.upload_progress.enabled")
    }

    /// The callback: false once the upload is cancelled.
    pub fn event(&mut self, host: &mut dyn Host, event: Event<'_>) -> bool {
        match event {
            Event::Start { content_length } => {
                ensure_init();
                self.content_length = content_length;
            }
            Event::FormData { name, value } => self.form_data(name, value),
            Event::FileStart {
                post_bytes,
                name,
                filename,
            } if tracked(self) => {
                self.file_start(host, post_bytes, name, filename);
                self.update(host, false);
            }
            Event::FileData {
                post_bytes,
                offset,
                length,
            } if tracked(self) => {
                if let Some(d) = &mut self.data {
                    if let Some(f) = d.files.last_mut() {
                        f.bytes_processed = offset + length;
                    }
                    d.bytes_processed = post_bytes;
                }
                self.update(host, false);
            }
            Event::FileEnd {
                post_bytes,
                temp_filename,
                cancel_upload,
            } if tracked(self) => {
                if let Some(d) = &mut self.data {
                    if let Some(f) = d.files.last_mut() {
                        if let Some(t) = temp_filename {
                            f.tmp_name = Some(t.to_vec());
                        }
                        f.error = cancel_upload;
                        f.done = true;
                    }
                    d.bytes_processed = post_bytes;
                }
                self.update(host, false);
            }
            Event::End { post_bytes } => {
                self.end(host, post_bytes);
                return true;
            }
            _ => {}
        }
        !self.cancel_upload
    }

    fn form_data(&mut self, name: &[u8], value: &[u8]) {
        if tracked(self) || value.is_empty() {
            return;
        }
        let name = c_str(name);
        if !use_only_cookies() && session_name() == name {
            self.sid = Some(value.to_vec());
        } else if ini(b"session.upload_progress.name") == name {
            let mut key = ini(b"session.upload_progress.prefix");
            key.extend_from_slice(value);
            self.key = Some(key);
            self.early_find_sid();
        }
    }

    /// php_session_rfc1867_early_find_sid.
    fn early_find_sid(&mut self) {
        let name = ArrayKey::from_bytes(&session_name());
        let find = |a: &PhpArray| match a.get(&name).map(deref) {
            Some(Value::Str(s)) => Some(s.as_bytes().to_vec()),
            _ => None,
        };
        let mut sid = None;
        if use_cookies() {
            sid = find(&self.cookie);
        }
        if sid.is_none() && !use_only_cookies() {
            sid = find(&self.get);
        }
        if sid.is_some() {
            self.sid = sid;
        }
    }

    fn file_start(&mut self, host: &mut dyn Host, post_bytes: i64, name: &[u8], filename: &[u8]) {
        if self.data.is_none() {
            // PS(rfc1867_freq): a percentage is kept as its negative.
            let freq = ini(b"session.upload_progress.freq");
            let n = c_atol(&freq) as i32 as i64;
            self.update_step = if freq.last() == Some(&b'%') {
                self.content_length.wrapping_mul(n) / 100
            } else {
                n
            };
            self.data = Some(Data {
                bytes_processed: post_bytes,
                done: false,
                files: Vec::new(),
            });
            // (php_rinit_session)
            let _ = reset_globals(host);
            let sid = self.sid.clone();
            ps(|p| {
                p.id = sid;
                p.send_cookie = false;
            });
        }
        if let Some(d) = &mut self.data {
            d.files.push(File {
                field_name: c_str(name).to_vec(),
                name: c_str(filename).to_vec(),
                tmp_name: None,
                error: 0,
                done: false,
                start_time: now() as i64,
                bytes_processed: post_bytes,
            });
        }
    }

    fn to_value(&self) -> Value {
        let Some(d) = &self.data else {
            return Value::Null;
        };
        let mut files = PhpArray::new();
        for f in &d.files {
            files.push(assoc([
                ("field_name", Value::str(f.field_name.clone())),
                ("name", Value::str(f.name.clone())),
                (
                    "tmp_name",
                    f.tmp_name.clone().map_or(Value::Null, Value::str),
                ),
                ("error", Value::Int(f.error)),
                ("done", Value::Bool(f.done)),
                ("start_time", Value::Int(f.start_time)),
                ("bytes_processed", Value::Int(f.bytes_processed)),
            ]));
        }
        assoc([
            ("start_time", Value::Int(self.request_time)),
            ("content_length", Value::Int(self.content_length)),
            ("bytes_processed", Value::Int(d.bytes_processed)),
            ("done", Value::Bool(d.done)),
            ("files", Value::Array(files)),
        ])
    }

    /// php_session_rfc1867_update.
    fn update(&mut self, host: &mut dyn Host, force: bool) {
        let processed = self.data.as_ref().map_or(0, |d| d.bytes_processed);
        if !force {
            if processed < self.next_update {
                return;
            }
            let min = Value::str(ini(b"session.upload_progress.min_freq"));
            let min_freq = conv::to_float(&min);
            if min_freq > 0.0 {
                let now = now();
                if now < self.next_update_time {
                    return;
                }
                self.next_update_time = now + min_freq;
            }
            self.next_update = processed.wrapping_add(self.update_step);
        }
        let value = self.to_value();
        let key = self.key.clone().unwrap_or_default();
        let mut cancel = false;
        let mut stored = self.stored;
        in_session(host, |_| {
            let Some(c) = session_vars() else {
                return;
            };
            let mut vars = c.borrow_mut();
            if let Value::Array(vars) = &mut *vars {
                // php_check_cancel_upload
                if let Some(Value::Array(a)) = vars.get(&ArrayKey::from_bytes(&key)).map(deref) {
                    let flag = a.get(&ArrayKey::from_bytes(b"cancel_upload"));
                    cancel = matches!(flag, Some(Value::Bool(true)));
                }
                vars.insert(ArrayKey::Str(PhpStr::from(&key[..])), value);
                stored = true;
            }
        });
        self.cancel_upload |= cancel;
        self.stored = stored;
    }

    fn end(&mut self, host: &mut dyn Host, post_bytes: i64) {
        if tracked(self) {
            if ini_bool(b"session.upload_progress.cleanup") {
                let key = self.key.take().unwrap_or_default();
                in_session(host, |_| delete_session_var(&key));
            } else if let Some(d) = &mut self.data {
                d.done = true;
                // (php separates the array it shares with $_SESSION, then
                // writes the count to the one it left)
                if !self.stored {
                    d.bytes_processed = post_bytes;
                }
                self.update(host, true);
            }
        }
        // $_SESSION was populated without its classes; RINIT starts over.
        let _ = reset_globals(host);
        super::reset_state();
        host.delete_global(b"_SESSION");
    }
}

/// php_session_initialize, `f` on `$_SESSION`, php_session_flush, with every
/// object kept as an incomplete one.
fn in_session(host: &mut dyn Host, f: impl FnOnce(&mut dyn Host)) {
    ps(|p| p.in_rfc1867_update = true);
    // (an exception has nobody to catch it yet)
    let _ = session_call(
        host,
        Some("PHP Request Startup".into()),
        |host| -> Result<(), Thrown> {
            if session_initialize(host, true)? && ps(|p| p.status) == ACTIVE {
                f(host);
                session_flush(host, true)?;
            }
            Ok(())
        },
    );
    ps(|p| p.in_rfc1867_update = false);
}
