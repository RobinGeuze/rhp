//! `include` / `require` / `eval`: resolving, compiling and installing a file's
//! program.

use std::cell::RefCell;
use std::rc::Rc;

use rhp_builtins::main::streams::stream_errors::{self, Code, StreamError};
use rhp_builtins::main::streams::userspace;
use rhp_builtins::{self as builtins, Host};
use rhp_bytecode::{FunctionProto, IncludeKind, Program, Reg};
use rhp_values::text::lossless;
use rhp_values::{Thrown, Value};

use crate::errors::UnwindResult;
use crate::{ini_bool, opcache, Frame, UnitBase, UnitFn, UnitId, Vm};

/// SAPI-injected callback that parses + compiles an included file's source into
/// a `Program`, keeping the VM compiler-agnostic (see the `includer` field).
pub(crate) type Includer = Box<dyn FnMut(&str, &[u8]) -> Result<Program, IncludeError>>;

/// An included file's source: a stream wrapper's contents, or an open
/// local file (read only when the compiled-script cache misses).
pub(crate) enum IncludeSource {
    Bytes(Vec<u8>),
    /// Read from a stream resource that already took its id.
    Streamed(Vec<u8>),
    File(std::fs::File),
    /// Not on disk, but a cached script that needn't be revalidated.
    Cached,
}

/// Why the SAPI's includer could not produce a `Program`.
#[derive(Debug)]
pub enum IncludeError {
    /// The parser refused the file: a catchable `class` (`ParseError`, or
    /// `CompileError` from a grammar action) at (file, `line`).
    Parse {
        class: &'static str,
        message: String,
        line: u32,
        /// The diagnostics the parser raised before it (level, message,
        /// line).
        diags: Vec<(i64, String, u32)>,
    },
    /// A compile error (E_COMPILE_ERROR) at `line`: a fatal error, not an
    /// exception — the request bails out (shutdown functions still run).
    /// `diags` are the diagnostics the compiler raised before it (level,
    /// message, line).
    Compile {
        message: String,
        line: u32,
        diags: Vec<(i64, String, u32)>,
    },
    /// Compiling went past php's hard memory limit at `line`: php exits
    /// there ([`Vm::compile_hard_limit`]), naming the line only when no
    /// code runs yet (the main script, preloading).
    HardLimit { line: u32 },
    /// Anything else (an unsupported construct, …).
    Thrown(Thrown),
}

impl From<Thrown> for IncludeError {
    fn from(t: Thrown) -> Self {
        IncludeError::Thrown(t)
    }
}

/// The wrapper of a URL an include reads as a stream.
enum IncludeUrl {
    /// http(s):// and ftp(s)://, which need allow_url_include.
    Remote(Vec<u8>),
    /// Any other, by its URL.
    Stream(Vec<u8>),
    /// None by that name.
    Unknown(Vec<u8>),
}

/// What came of an include through a stream wrapper.
enum StreamInclude {
    /// The file's name (`opened_path`) and contents.
    Opened(Vec<u8>, Vec<u8>),
    /// The open failed for that reason, or the failure is reported already.
    Failed(Option<String>),
    AlreadyIncluded,
}

/// What a wrapper logged about a failed open.
fn wrapper_reason() -> String {
    builtins::main::streams::take_wrapper_error().unwrap_or_else(|| "operation failed".to_string())
}

impl Vm {
    /// The diagnostics php's compiler raised for a file just loaded: once
    /// per compile, or on every load from opcache with
    /// `opcache.record_warnings`.
    pub fn emit_compile_diags(&mut self, prog: &Program) {
        if prog.compile_diags.is_empty()
            || (prog.compile_diags_reported.replace(true)
                && !ini_bool(&self.ini_get(b"opcache.record_warnings").unwrap_or_default()))
        {
            return;
        }
        for (level, msg, line) in &prog.compile_diags {
            let file = prog.main.debug.file.as_bytes().to_vec();
            self.raise_error_at(*level, &rhp_values::text::bytes(msg), file, *line as i64);
        }
    }

    /// The diagnostics of `prog`, just compiled, before its declarations are
    /// installed. php declares a file's functions while it compiles: one
    /// whose name is taken stops the compile there, so only what was raised
    /// before it shows, and for a file (not for `eval`) without the user
    /// error handler, as the errors compile_file recorded are reported by
    /// the fatal error.
    pub(crate) fn report_compiled(&mut self, prog: &Program, eval: bool) {
        if prog.compile_diags.is_empty() {
            return;
        }
        let taken = prog
            .functions
            .iter()
            .skip(prog.num_prelude_functions)
            .find(|f| self.function_declared(&f.name.as_bytes().to_ascii_lowercase()))
            .map(|f| f.meta.end_line);
        let Some(line) = taken else {
            self.emit_compile_diags(prog);
            return;
        };
        let file = prog.main.debug.file.as_bytes().to_vec();
        for (level, msg, l) in prog.compile_diags.iter().filter(|d| d.2 <= line) {
            self.raise_error_at_ex(
                *level,
                &rhp_values::text::bytes(msg),
                file.clone(),
                *l as i64,
                eval,
            );
        }
    }

    /// Install the SAPI's file-inclusion callback (parse + compile a path's
    /// source to a `Program`). Without it, `include`/`require` raise an error.
    pub fn set_includer(
        &mut self,
        f: impl FnMut(&str, &[u8]) -> Result<Program, IncludeError> + 'static,
    ) {
        self.includer = Some(Box::new(f));
    }

    /// Execute one `include`/`require` at runtime: resolve the path, (compile &)
    /// run the file, and return its value (default `1`, or `false` for a missing
    /// `include`). `require` of a missing file is fatal.
    /// `eval($code)`: compile the PHP source at runtime and run it in the current
    /// variable scope (`top`). Returns the script's return value (Null if none).
    pub(crate) fn do_eval(&mut self, top: usize, src: Reg) -> Result<Value, Thrown> {
        // zval_try_get_string: __toString for an object, its exception or
        // "could not be converted" Error.
        let v = self.reg_r(top, src)?;
        let code = match &v {
            Value::Str(s) => s.as_bytes().to_vec(),
            v => self.to_string_vm(v)?,
        };
        // compile_string compiles nothing for "": eval() is false.
        if code.is_empty() {
            return Ok(Value::Bool(false));
        }
        // eval() code is already in PHP mode; prepend an open tag so the parser
        // (which starts in inline/HTML mode) enters PHP.
        let mut source = b"<?php ".to_vec();
        source.extend_from_slice(&code);
        // php names eval'd code "FILE(LINE) : eval()'d code" (its __FILE__, getFile()).
        let file = format!(
            "{}({}) : eval()'d code",
            lossless(&self.current_file(top)),
            self.current_line(top)
        );

        let mut cb = self
            .includer
            .take()
            .ok_or_else(|| Thrown::error("Error", "eval is not available"))?;
        let compiled = cb(&file, &source);
        self.includer = Some(cb);
        // compile_string records no errors: the user handler sees the
        // diagnostics even when the compile then fails.
        let compiled = compiled.map_err(|e| self.include_error(e, &file, true));
        let prog = Rc::new(compiled?);
        self.report_compiled(&prog, true);

        // eval()'d declarations are preloaded too (recorded without a file).
        let (main, unit) = self.install_file(b"", &prog)?;
        // An error handler threw on a diagnostic: the file's declarations
        // stay, its code does not run.
        if let Some(t) = self.pending_throw.take() {
            return Err(t);
        }
        self.run_included(main, unit, top, "eval")
    }

    /// What an includer's failure throws: a syntax error becomes a
    /// ParseError object located in the included file (or eval()'d code) at
    /// the error's line. `eval` is set for eval()'d code.
    pub(crate) fn include_error(&mut self, e: IncludeError, file: &str, eval: bool) -> Thrown {
        match e {
            IncludeError::Thrown(t) => t,
            // php names the executing include or eval, not the file it
            // was compiling (zend_mm_hard_limit_error).
            IncludeError::HardLimit { .. } => self.compile_hard_limit(None),
            IncludeError::Compile {
                message,
                line,
                diags,
            } => {
                self.compile_failed(&message, file.as_bytes(), line, &diags, eval);
                Thrown::Exit(255)
            }
            // raised outside the file: where the include/eval runs
            IncludeError::Parse {
                class,
                message,
                line,
                diags,
            } => {
                self.emit_parse_diags(file.as_bytes(), &diags);
                if line == 0 {
                    // raised outside the file: where the include/eval runs
                    return Thrown::error(class, message);
                }
                self.materialize(
                    Thrown::error(class, message),
                    Some((file.as_bytes().to_vec(), line)),
                )
            }
        }
    }

    /// The diagnostics the parser raised in `file` before it failed.
    pub fn emit_parse_diags(&mut self, file: &[u8], diags: &[(i64, String, u32)]) {
        for (level, msg, l) in diags {
            self.raise_error_at(
                *level,
                &rhp_values::text::bytes(msg),
                file.to_vec(),
                *l as i64,
            );
        }
    }

    /// A file failed to compile: the diagnostics raised before the error,
    /// then the error itself ([`Vm::compile_error`]). php's compile_file
    /// records the diagnostics, so they skip the user error handler when it
    /// bails out; eval()'d code (`user_handler`) is not recorded.
    pub fn compile_failed(
        &mut self,
        message: &str,
        file: &[u8],
        line: u32,
        diags: &[(i64, String, u32)],
        user_handler: bool,
    ) {
        for (level, msg, l) in diags {
            self.raise_error_at_ex(
                *level,
                &rhp_values::text::bytes(msg),
                file.to_vec(),
                *l as i64,
                user_handler,
            );
        }
        self.compile_error(message, file, line);
    }

    /// php_error_cb for an E_COMPILE_ERROR at `file:line`: recorded for
    /// error_get_last(), displayed with php 8.5's backtrace (the frames
    /// running the include/eval, `#0 {main}` for the main script), and
    /// objects are no longer destructed. The caller bails out (exit 255).
    pub fn compile_error(&mut self, message: &str, file: &[u8], line: u32) {
        let trace = self.fatal_trace();
        let line = line as i64;
        self.last_error = Some((
            64,
            rhp_values::text::bytes(message).into_owned(),
            file.to_vec(),
            line,
        ));
        self.display_error_trace(
            64,
            "Fatal error",
            &rhp_values::text::bytes(message),
            file,
            line,
            &trace,
        );
        self.destructibles.clear();
        self.unclean_shutdown = true;
    }

    /// The main script failed to parse: php reports the uncaught `class`
    /// (zend_exception_error) as `Parse error: …` (E_PARSE) or, for a
    /// CompileError, `Fatal error: …` (E_COMPILE_ERROR) through the usual
    /// display/log path (exit status 255 is the SAPI's job).
    /// The main script did not compile; with auto_prepend_file set the
    /// request runs it first, then reports this (`file` is the script).
    pub fn defer_main_compile_error(&mut self, file: &[u8], e: IncludeError) {
        self.main_compile_error = Some((file.to_vec(), e));
    }

    /// The main script does not open: the request runs auto_prepend_file,
    /// then fails to require `path`.
    pub fn defer_main_unopened(&mut self, path: &str) {
        self.main_unopened = Some(path.to_string());
    }

    /// Report the main script's compile error `e`; the request then ends
    /// as after a fatal error (shutdown functions still run).
    pub(crate) fn main_compile_failed(&mut self, file: &[u8], e: IncludeError) -> Thrown {
        let name = lossless(file).into_owned();
        match e {
            IncludeError::Parse {
                class,
                message,
                line,
                diags,
            } => {
                self.emit_parse_diags(file, &diags);
                self.report_parse_error(class, &message, &name, line);
                Thrown::Exit(255)
            }
            IncludeError::Compile {
                message,
                line,
                diags,
            } => {
                self.compile_failed(&message, file, line, &diags, false);
                Thrown::Exit(255)
            }
            IncludeError::HardLimit { line } => self.compile_hard_limit(Some((file, line))),
            IncludeError::Thrown(t) => t,
        }
    }

    pub fn report_parse_error(&mut self, class: &str, message: &str, file: &str, line: u32) {
        let (ty, label) = if class == "ParseError" {
            (4, "Parse error")
        } else {
            (64, "Fatal error")
        };
        self.display_error(
            ty,
            label,
            &rhp_values::text::bytes(message),
            file.as_bytes(),
            line as i64,
        );
        // php_error_cb records it (error_get_last(), the cli-server's log).
        self.last_error = Some((
            ty,
            rhp_values::text::bytes(message).into_owned(),
            file.as_bytes().to_vec(),
            line as i64,
        ));
    }

    /// php_stream_display_wrapper_errors for include `fname`: a stream
    /// error, so an operation the include runs in reports it.
    pub(crate) fn include_open_failed(
        &mut self,
        fname: &'static str,
        label: &'static str,
        reason: &str,
    ) -> Result<(), Thrown> {
        let label = if reason == builtins::NO_SUITABLE_WRAPPER {
            stream_errors::NO_WRAPPER
        } else {
            label
        };
        let msg = format!("Failed to open stream: {reason}");
        stream_errors::push(StreamError::warning(Code::OpenFailed, label, msg));
        // (an include around the code that runs this one)
        let outer = self.include_docref.take();
        let r = stream_errors::end(self, fname);
        self.include_docref = outer;
        r
    }

    /// An include's docref warning.
    pub(crate) fn include_warning(&mut self, msg: &[u8]) -> Result<(), Thrown> {
        let msg = self.docref_message(msg).into_owned();
        self.diag(builtins::E_WARNING, &msg)
    }

    /// How an include opens `path` when that is a URL of a wrapper whose
    /// streams it reads (not phar://, whose files opcache may have, nor
    /// data:). `path` may name no wrapper there is.
    fn stream_include_kind(&self, path: &[u8]) -> Option<IncludeUrl> {
        use builtins::main::streams;
        // (Asked only about a path that has a scheme.)
        let known = |s: &[u8]| {
            let schemes = builtins::Host::stream_wrapper_schemes(self);
            schemes.iter().any(|k| k == s)
        };
        Some(match streams::locate_url_wrapper(path, known) {
            streams::Located::Unknown(name) => IncludeUrl::Unknown(name),
            streams::Located::Wrapper(url) => {
                let scheme = streams::split_scheme(&url).0;
                if streams::is_data_url(&url) || scheme == b"phar" {
                    return None;
                }
                if matches!(scheme, b"http" | b"https" | b"ftp" | b"ftps") {
                    IncludeUrl::Remote(url)
                } else {
                    IncludeUrl::Stream(url)
                }
            }
            _ => return None,
        })
    }

    /// php_stream_locate_url_wrapper's warning about a URL wrapper while ini
    /// setting `off` is.
    fn include_url_refused(
        &mut self,
        kind: IncludeKind,
        path: &[u8],
        off: &str,
    ) -> Result<(), Thrown> {
        let n = path.iter().position(|&b| b == b':').unwrap_or(0);
        let msg = [
            kind.name().as_bytes(),
            b"(): ",
            &path[..n],
            b":// wrapper is disabled in the server configuration by ",
            off.as_bytes(),
            b"=0",
        ];
        self.include_warning(&msg.concat())
    }

    /// The stream layer's open of an include's `url`, whose errors name the
    /// include.
    fn open_for_include(&mut self, kind: IncludeKind, url: &[u8]) -> Option<Value> {
        self.include_docref = Some(kind.name());
        self.include_docref_depth = self.stack.len();
        self.open_options = crate::user_streams::INCLUDE_OPTIONS;
        let res = builtins::Host::stream_open_ctx(self, url, b"rb", &Value::Null);
        self.include_docref = None;
        res
    }

    /// php_stream_open_for_zend_ex on a URL and zend_stream_fixup's read.
    fn stream_include(
        &mut self,
        kind: IncludeKind,
        path: &[u8],
        how: IncludeUrl,
    ) -> Result<StreamInclude, Thrown> {
        use builtins::main::streams;
        let fname = kind.name();
        let opened = match &how {
            IncludeUrl::Unknown(name) => {
                // (the _once forms resolve the name first)
                let msg = [
                    fname.as_bytes(),
                    b"(): Unable to find the wrapper \"",
                    name,
                    b"\" - did you forget to enable it when you configured PHP?",
                ]
                .concat();
                for _ in 0..if kind.is_once() { 3 } else { 2 } {
                    self.include_warning(&msg)?;
                }
                return Ok(StreamInclude::Failed(Some(streams::strerror(2)))); // ENOENT
            }
            IncludeUrl::Remote(url) => {
                let off = ["allow_url_fopen", "allow_url_include"]
                    .into_iter()
                    .find(|n| !crate::ini_bool(&self.ini_get(n.as_bytes()).unwrap_or_default()));
                if let Some(off) = off {
                    self.include_url_refused(kind, path, off)?;
                    let reason = builtins::NO_SUITABLE_WRAPPER.to_string();
                    return Ok(StreamInclude::Failed(Some(reason)));
                }
                self.include_docref = Some(fname);
                self.include_docref_depth = self.stack.len();
                let ctx = builtins::Host::default_stream_context(self);
                let r = builtins::http_fopen_wrapper::open(self, fname, url, b"rb", &ctx, false);
                self.include_docref = None;
                match r? {
                    Some(res) => Some(res),
                    None => return Ok(StreamInclude::Failed(None)),
                }
            }
            // (STREAM_OPEN_FOR_INCLUDE: the plain files opener takes nothing
            // but regular files; the bzip2 wrapper opens a file itself)
            IncludeUrl::Stream(url)
                if streams::plain_under(url).is_some_and(|f| {
                    let by = url[..url.len() - f.len()].to_ascii_lowercase();
                    !by.ends_with(b"compress.bzip2://")
                        && streams::sys_stat(streams::file_path(f), false)
                            .is_some_and(|s| !s.is_regular)
                }) =>
            {
                // (opened and closed again)
                self.next_resource_id += 1;
                None
            }
            IncludeUrl::Stream(url) => self.open_for_include(kind, url),
        };
        if let Some(t) = self.pending_throw.take() {
            return Err(t);
        }
        let Some(res) = opened else {
            return Ok(StreamInclude::Failed(Some(wrapper_reason())));
        };
        let key = streams::opened_path(path).unwrap_or_else(|| path.to_vec());
        let known = kind.is_once()
            && (self.included_files.contains(&key)
                || self.main_included_path().as_ref() == Some(&key));
        self.include_docref = Some(fname);
        self.include_docref_depth = self.stack.len();
        let data = if known {
            None
        } else {
            self.stream_read_all_for_include(&res)
        };
        builtins::Host::stream_close(self, &res);
        self.flush_stream_diags(fname, &[]);
        self.include_docref = None;
        if let Some(t) = self.pending_throw.take() {
            return Err(t);
        }
        Ok(match data {
            _ if known => StreamInclude::AlreadyIncluded,
            Some(data) => StreamInclude::Opened(key, data),
            None => {
                // a failed read fails the include without a reason; the
                // _once forms have listed the file by then
                if kind.is_once() {
                    self.included_files.insert(key);
                }
                StreamInclude::Failed(None)
            }
        })
    }

    pub(crate) fn do_include(
        &mut self,
        top: usize,
        raw_path: Vec<u8>,
        kind: IncludeKind,
    ) -> Result<Value, Thrown> {
        // Taken first: user code that runs while the file loads (a stream
        // wrapper, an error handler for a compile warning, an autoloader)
        // may include files of its own.
        let primary = std::mem::take(&mut self.primary_next);
        // php_stream_open_wrapper_ex refuses an empty name (the _once
        // forms resolve it first, as the working directory, and fail to
        // open that).
        if raw_path.is_empty() && !kind.is_once() {
            return Err(Thrown::error("ValueError", "Path must not be empty"));
        }
        builtins::main::streams::clear_errno();
        // php looks a script up in opcache by the name it was asked for
        // before opening anything ([`Vm::opcache_lookup_name`]): a cached
        // script needs no open, and no realpath or stat while its revalidate
        // window lasts; a file that is gone may still be served.
        // data: URLs (php's rfc2397 wrapper, a URL wrapper): only with
        // allow_url_fopen and allow_url_include.
        let mut reason_override = None;
        // zend_include_or_eval opens no name with a NUL.
        let nul = raw_path.iter().position(|&b| b == 0);
        let mut quiet_open = nul.is_some();
        let mut user_stream = None;
        let resolved = match nul {
            Some(_) => None,
            None => self.resolve_in_wrapper(top, &raw_path),
        };
        if let Some(t) = self.pending_throw.take() {
            return Err(t);
        }
        let user = if self.user_wrappers.is_empty() || nul.is_some() {
            None
        } else {
            self.user_include(&raw_path, resolved.as_deref(), kind)?
        };
        // (phar:// serves what was found in it)
        let raw_path = match resolved {
            Some(url) if user.is_none() && userspace::protocol_len(&url).is_some() => url,
            _ => raw_path,
        };
        let path_str = lossless(&raw_path).into_owned();
        let found = if let Some(u) = user {
            match u {
                crate::user_streams::UserInclude::Opened { key, data, stream } => {
                    user_stream = Some(stream);
                    Some((key, IncludeSource::Streamed(data)))
                }
                crate::user_streams::UserInclude::Failed(reason) => {
                    quiet_open = reason.is_none();
                    reason_override = reason;
                    None
                }
                crate::user_streams::UserInclude::AlreadyIncluded => return Ok(Value::Bool(true)),
            }
        } else if nul.is_some() {
            None
        } else if let builtins::main::streams::Located::RemoteHost =
            builtins::main::streams::locate_url_wrapper(&raw_path, |_| true)
        {
            let msg = [
                kind.name().as_bytes(),
                b"(): Remote host file access not supported, ",
                &raw_path,
            ];
            self.include_warning(&msg.concat())?;
            reason_override = Some("no suitable wrapper could be found".to_string());
            None
        } else if userspace::include_refused(self, &raw_path) {
            // the php:// wrapper's STREAM_OPEN_FOR_INCLUDE checks
            reason_override = Some("operation failed".to_string());
            None
        } else if let Some(how) = self.stream_include_kind(&raw_path) {
            match self.stream_include(kind, &raw_path, how)? {
                StreamInclude::Opened(key, data) => Some((key, IncludeSource::Streamed(data))),
                StreamInclude::Failed(reason) => {
                    quiet_open = reason.is_none();
                    reason_override = reason;
                    None
                }
                StreamInclude::AlreadyIncluded => return Ok(Value::Bool(true)),
            }
        } else if builtins::main::streams::is_data_url(&raw_path) {
            let on = |vm: &Self, n: &[u8]| crate::ini_bool(&vm.ini_get(n).unwrap_or_default());
            let off = if !on(self, b"allow_url_fopen") {
                Some("allow_url_fopen")
            } else if !on(self, b"allow_url_include") {
                Some("allow_url_include")
            } else {
                None
            };
            if let Some(off) = off {
                self.include_url_refused(kind, &raw_path, off)?;
                reason_override = Some("no suitable wrapper could be found".to_string());
                None
            } else {
                match builtins::main::streams::parse_data_url(&raw_path) {
                    Ok((data, _)) => Some((raw_path.clone(), IncludeSource::Bytes(data))),
                    Err(e) => {
                        reason_override = Some(e.to_string());
                        None
                    }
                }
            }
        } else if let Some(real) = self.opcache_lookup_name(top, &raw_path) {
            Some((real, IncludeSource::Cached))
        } else {
            let found = self.resolve_include_file(top, &path_str).or_else(|| {
                self.opcache_cached_name(&raw_path)
                    .map(|real| (real, IncludeSource::Cached))
            });
            if found.is_none() && builtins::main::streams::split_scheme(&raw_path).0 != b"file" {
                // what phar:// has to say about it
                if let Some(res) = self.open_for_include(kind, &raw_path) {
                    builtins::Host::stream_close(self, &res);
                }
                reason_override = Some(wrapper_reason());
            }
            found
        };
        // The plain-files opener's open_basedir check of the resolved path.
        let found = match found {
            Some((real, IncludeSource::File(_)))
                if builtins::main::fopen_wrappers::active()
                    && !builtins::main::fopen_wrappers::check_queued(&real, true) =>
            {
                self.flush_stream_diags(kind.name(), &[]);
                None
            }
            // Not found: the plain opener still checks the name as given.
            None if reason_override.is_none()
                && nul.is_none()
                && !path_str.is_empty()
                && builtins::main::fopen_wrappers::active()
                && builtins::main::streams::split_scheme(&raw_path).0 == b"file"
                && !builtins::main::fopen_wrappers::check_queued(
                    builtins::main::streams::file_path(&raw_path),
                    true,
                ) =>
            {
                self.flush_stream_diags(kind.name(), &[]);
                None
            }
            f => f,
        };
        let (realpath, source) = match found {
            Some(found) => found,
            None => {
                // php_stream_open_for_zend_ex's warning, then the include's.
                let fname = kind.name();
                let ip = lossless(&self.ini_get(b"include_path").unwrap_or_default()).into_owned();
                let reason = if (path_str.is_empty() && !kind.is_once()) || quiet_open {
                    None
                } else if let Some(r) = reason_override {
                    Some(r)
                } else {
                    Some(match builtins::main::streams::last_errno() {
                        Some(c) => builtins::main::streams::strerror(c),
                        None => builtins::main::streams::strerror(2), // ENOENT
                    })
                };
                if let Some(reason) = reason {
                    let label = stream_errors::wrapper_label(self, &raw_path);
                    self.include_open_failed(fname, label, &reason)?;
                }
                let shown = &raw_path[..nul.unwrap_or(raw_path.len())];
                let shown = builtins::http_fopen_wrapper::strip_url_passwd(shown);
                if kind.is_require() {
                    let path_str = lossless(&shown);
                    return Err(Thrown::error(
                        "Error",
                        format!("Failed opening required '{path_str}' (include_path='{ip}')"),
                    ));
                }
                self.failed_opening(fname, &shown, ip.as_bytes())?;
                return Ok(Value::Bool(false));
            }
        };

        // `_once`: skip a file already included (count it as included before
        // running the body, so recursive `_once` includes terminate).
        if kind.is_once()
            && (self.included_files.contains(&realpath)
                || self.main_included_path().as_ref() == Some(&realpath))
        {
            self.opcache_note_once(&raw_path, &realpath);
            return Ok(Value::Bool(true));
        }
        if kind.is_once() {
            self.included_files.insert(realpath.clone());
        }

        if realpath.starts_with(b"phar://") {
            builtins::phar_included(self, &realpath);
        }
        // php's phar extension compiles an archive's stub for the archive.
        let source = match builtins::phar_compiled(self, &realpath, false) {
            None => source,
            Some(builtins::PharCompiled::Code(code)) => IncludeSource::Bytes(code),
            Some(builtins::PharCompiled::NoStub(url, reason)) => {
                let reason = reason.unwrap_or_else(|| {
                    if let Some(res) = self.open_for_include(kind, &url) {
                        builtins::Host::stream_close(self, &res);
                    }
                    wrapper_reason()
                });
                self.include_open_failed(kind.name(), "phar", &reason)?;
                source
            }
        };
        let prog = self.compile_included_file(&realpath, raw_path.as_slice(), source, primary);
        // zend_destroy_file_handle: the stream closes after compiling
        if let Some(s) = user_stream.take() {
            if let Err(Thrown::Exit(c)) = &prog {
                self.pending_throw.get_or_insert(Thrown::Exit(*c));
                self.end_include_stream(s);
                self.pending_throw = None;
            } else {
                self.include_docref = Some(kind.name());
                self.include_docref_depth = self.stack.len();
                self.close_user_state(Some(s));
                self.include_docref = None;
            }
        }
        let prog = prog?;
        // (compile_filename lists what compiled)
        self.included_files.insert(realpath.clone());
        self.report_compiled(&prog, false);
        let (main, unit) = self.install_file(&realpath, &prog)?;
        if let Some(t) = self.pending_throw.take() {
            return Err(t);
        }
        let ret = if primary {
            self.run_as_primary(main, unit)?
        } else {
            // zend_execute() by an internal function: the file runs in the
            // scope of the code that called it (zend_rebuild_symbol_table).
            let scope = match self.stack[top].proto.is_internal() {
                true => (0..top).rev().find(|&i| !self.is_internal_frame(i)),
                false => None,
            };
            self.run_included(main, unit, scope.unwrap_or(top), kind.name())?
        };
        // A file with no `return` yields int(1).
        Ok(match ret {
            Value::Null => Value::Int(1),
            v => v,
        })
    }

    /// do_bind_function_error's message for redeclaring user function
    /// `lc` (lowercase) as `name`.
    pub(crate) fn redeclare_function_msg(&self, lc: &[u8], name: &rhp_values::PhpStr) -> String {
        let name = lossless(name.as_bytes());
        let old = self.fn_names.get(lc).map(|&i| &self.functions[i].proto);
        match old.filter(|p| !p.is_internal()) {
            Some(old) => format!(
                "Cannot redeclare function {name}() (previously declared in {}:{})",
                lossless(old.debug.file.as_bytes()),
                old.meta.start_line
            ),
            None => format!("Cannot redeclare function {name}()"),
        }
    }

    /// php -l: the first top-level function of `prog` whose name an
    /// internal function has (zend_begin_func_decl's compile error), as
    /// (message, line).
    pub fn internal_redeclaration(&self, prog: &Program) -> Option<(String, u32)> {
        prog.functions
            .iter()
            .skip(prog.num_prelude_functions)
            .find_map(|proto| {
                let lc = proto.name.as_bytes().to_ascii_lowercase();
                self.function_declared(&lc).then(|| {
                    (
                        self.redeclare_function_msg(&lc, &proto.name),
                        proto.meta.start_line,
                    )
                })
            })
    }

    /// Whether declaring user function `lc` (lowercase) clashes with one
    /// in the function table: a user function, or an internal one (a
    /// builtin left after disable_functions, or a prelude function).
    pub(crate) fn function_declared(&self, lc: &[u8]) -> bool {
        self.fn_names.contains_key(lc) || crate::calls::user_visible_builtin(lc)
    }

    /// The main script as an included file (`get_included_files()`, the
    /// `_once` check): when it is a real file, not `-r` code or a script
    /// read from stdin.
    pub(crate) fn main_included_path(&self) -> Option<Vec<u8>> {
        self.main_script_path.clone().or_else(|| {
            let f = self.stack.first()?.proto.debug.file.as_bytes();
            builtins::zend::virtual_cwd::os_path(f)
                .is_file()
                .then(|| f.to_vec())
        })
    }

    /// Compile an included file through the compiled-script cache (a
    /// local file) or directly (a stream wrapper's contents). With no code
    /// running (`primary`: php_execute_script's files) a parse error is no
    /// exception a handler could get.
    pub(crate) fn compile_included_file(
        &mut self,
        realpath: &[u8],
        given: &[u8],
        source: IncludeSource,
        primary: bool,
    ) -> Result<Rc<Program>, Thrown> {
        let rp_str = String::from_utf8_lossy(realpath).into_owned();
        let mut compile = |vm: &mut Vm, src: &[u8]| -> Result<Program, IncludeError> {
            // Compile via the SAPI-provided callback (keeps the VM compiler-agnostic).
            let mut cb = vm
                .includer
                .take()
                .ok_or_else(|| Thrown::error("Error", "file inclusion is not available"))?;
            let r = cb(&rp_str, src);
            vm.includer = Some(cb);
            r
        };
        // php opens an included file as a stream resource (closed again
        // after compiling), which uses up a resource id — unless opcache
        // finds the script by the name it was asked for.
        let opened = std::cell::Cell::new(false);
        let compiled = match source {
            // php's opcache caches phar:// scripts too (is_cacheable_stream_path),
            // so their compiled code stays out of the request's memory.
            IncludeSource::Bytes(src) if opcache::is_cacheable_stream_path(realpath) => {
                opened.set(!self.opcache_has_name(given, realpath));
                let mut src = Some(src);
                let mut read = || {
                    opened.set(true);
                    src.take().unwrap_or_default()
                };
                self.opcache_compile(
                    realpath,
                    given,
                    opcache::Kind::Include,
                    false,
                    &mut read,
                    &mut compile,
                )
            }
            IncludeSource::Bytes(src) => {
                opened.set(true);
                compile(self, &src).map(Rc::new)
            }
            IncludeSource::Streamed(src) => compile(self, &src).map(Rc::new),
            IncludeSource::Cached => self.opcache_compile(
                realpath,
                given,
                opcache::Kind::Include,
                true,
                &mut Vec::new,
                &mut compile,
            ),
            IncludeSource::File(mut f) => {
                opened.set(!self.opcache_has_name(given, realpath));
                let mut read = || {
                    opened.set(true);
                    let mut src = Vec::new();
                    let _ = rhp_values::mem::read_to_end(&mut f, &mut src);
                    src
                };
                self.opcache_compile(
                    realpath,
                    given,
                    opcache::Kind::Include,
                    false,
                    &mut read,
                    &mut compile,
                )
            }
        };
        if opened.get() {
            self.next_resource_id += 1;
        }
        compiled.map_err(|e| {
            if primary {
                self.main_compile_failed(realpath, e)
            } else {
                self.include_error(e, &rp_str, false)
            }
        })
    }

    /// Compile a request's main script (`path` resolved, `given` as named,
    /// `source` read) through the compiled-script cache: `compile` runs
    /// only on a miss.
    pub fn compile_main(
        &mut self,
        path: &str,
        given: &str,
        source: Vec<u8>,
        compile: impl FnOnce(&[u8]) -> Result<Program, IncludeError>,
    ) -> Result<Rc<Program>, IncludeError> {
        if let Some(builtins::PharCompiled::Code(code)) =
            builtins::phar_compiled(self, path.as_bytes(), true)
        {
            return compile(&code).map(Rc::new);
        }
        let mut source = Some(source);
        let mut compile = Some(compile);
        self.opcache_compile(
            path.as_bytes(),
            given.as_bytes(),
            opcache::Kind::Main,
            false,
            &mut || source.take().unwrap_or_default(),
            &mut |_, src| (compile.take().expect("one compile per load"))(src),
        )
    }

    /// Resolve an include path to `(key, source)`: for a schemed URL
    /// (`phar://`, …) the wrapper's contents; otherwise the real path of
    /// the first candidate ([`Vm::include_candidates`]) that opens as a
    /// file, resolved through the realpath cache.
    pub(crate) fn resolve_include_file(
        &self,
        top: usize,
        path: &str,
    ) -> Option<(Vec<u8>, IncludeSource)> {
        // Schemed URLs: no candidate search — the wrapper owns resolution. The
        // returned key (→ `__FILE__`/`__DIR__`/`_once`) is the normalized URL.
        let (scheme, _) = builtins::main::streams::split_scheme(path.as_bytes());
        if scheme != b"file" {
            let url = &[
                &scheme.to_ascii_lowercase()[..],
                &path.as_bytes()[scheme.len()..],
            ]
            .concat();
            let w = self.wrapper_for(url)?;
            if let Some((name, src)) = w.include_contents(url) {
                return Some((name, IncludeSource::Bytes(src)));
            }
            let src = w.get_contents(url)?;
            let key = w.canonical(url).unwrap_or_else(|| normalize_url(url));
            return Some((key, IncludeSource::Bytes(src)));
        }
        // php_resolve_path: a `file://` URL is the plain path it names,
        // realpath'd, with no include_path search.
        let file_url = path.len() >= 7 && path.as_bytes()[..7].eq_ignore_ascii_case(b"file://");
        let candidates = if file_url {
            use std::os::unix::ffi::OsStrExt;
            let p = builtins::main::streams::file_path(path.as_bytes());
            vec![std::path::PathBuf::from(std::ffi::OsStr::from_bytes(p))]
        } else {
            self.include_candidates(top, path)
        };
        for cand in candidates {
            use std::os::unix::ffi::OsStrExt;
            // tsrm_realpath, through the realpath cache.
            let Some(real) = builtins::zend::virtual_cwd::realpath(cand.as_os_str().as_bytes())
            else {
                continue;
            };
            let real_path = std::ffi::OsStr::from_bytes(&real);
            // php_resolve_path stops at the first name that resolves; an
            // include then opens regular files only (_php_stream_fopen).
            let f = std::fs::File::open(real_path)
                .inspect_err(builtins::main::streams::note_io_err)
                .ok()
                .filter(|f| f.metadata().map_or(true, |m| m.is_file()));
            return f.map(|f| (real, IncludeSource::File(f)));
        }
        None
    }

    /// php_resolve_path of a name that a wrapper may serve: a user wrapper
    /// is registered, or include_path or the directory of the running file
    /// is in one (`phar://`). Other names are looked up as the file opens.
    fn resolve_in_wrapper(&mut self, top: usize, name: &[u8]) -> Option<Vec<u8>> {
        if userspace::protocol_len(name).is_some() {
            return None;
        }
        if let Some(found) = builtins::phar_find_in_include_path(self, name) {
            return Some(found);
        }
        if self.user_wrappers.is_empty() {
            let local = matches!(name.first(), None | Some(b'/'))
                || name.starts_with(b"./")
                || name.starts_with(b"../");
            let in_wrapper = |s: &[u8]| s.windows(3).any(|w| w == b"://");
            if local
                || !in_wrapper(&self.ini_get(b"include_path").unwrap_or_default())
                    && userspace::protocol_len(self.stack[top].proto.debug.file.as_bytes())
                        .is_none()
            {
                return None;
            }
        }
        userspace::resolve_path(self, name)
    }

    /// The paths an include of `path` (no scheme) tries, in
    /// php_resolve_path's order: an absolute or `./` / `../` path as is
    /// (relative to the request's working directory), else each
    /// include_path entry, then the including file's directory, then the
    /// name relative to the working directory.
    fn include_candidates(&self, top: usize, path: &str) -> Vec<std::path::PathBuf> {
        use std::path::Path;
        let p = Path::new(path);
        let mut candidates = Vec::new();
        let include_path = self.ini_get(b"include_path").unwrap_or_default();
        let dotted = path.starts_with("./") || path.starts_with("../");
        if p.is_absolute() || dotted || include_path.is_empty() {
            candidates.push(p.to_path_buf());
        } else {
            for dir in include_path.split(|&c| c == b':') {
                // Entries that are stream wrappers (`phar://…`) aren't searched.
                if dir.is_empty() || dir.windows(3).any(|w| w == b"://") {
                    continue;
                }
                candidates.push(Path::new(&*String::from_utf8_lossy(dir)).join(p));
            }
            let cur = self.current_file(top);
            let cur = String::from_utf8_lossy(&cur).into_owned();
            if let Some(dir) = Path::new(&cur).parent().filter(|d| d.is_absolute()) {
                candidates.push(dir.join(p));
            }
            candidates.push(p.to_path_buf());
        }
        candidates
    }

    /// php_resolve_path for a local path (zend_resolve_path without
    /// opcache): the real path of the first candidate that exists.
    pub(crate) fn resolve_include_path(&self, top: usize, path: &[u8]) -> Option<Vec<u8>> {
        use std::os::unix::ffi::OsStrExt;
        let path = String::from_utf8_lossy(path);
        self.include_candidates(top, &path)
            .iter()
            .find_map(|c| builtins::zend::virtual_cwd::realpath(c.as_os_str().as_bytes()))
    }

    /// [`Vm::install_included`] for a file: recorded while preloading, and
    /// without redeclaring what preloading already declared from it.
    pub(crate) fn install_file(
        &mut self,
        path: &[u8],
        prog: &Rc<Program>,
    ) -> Result<(Rc<FunctionProto>, UnitId), Thrown> {
        let at = (
            self.closures.len(),
            self.decl_classes.len(),
            self.functions.len(),
        );
        let preloaded = self.preloaded.as_ref().is_some_and(|p| p.has_file(path));
        let main = self.install_included(prog, preloaded)?;
        if let Some(rec) = self.preload_rec.as_mut() {
            rec.push(opcache::PreloadRec::new(
                path,
                prog.clone(),
                false,
                at,
                self.functions.len() - at.2,
            ));
        }
        Ok(main)
    }

    /// Start a unit for `prog`: record where its file-local indices start
    /// and append its closures. When the last unit added no closures and
    /// no class declarations, its base is this one's and `prog` shares it,
    /// so a file included in a loop does not grow the table.
    pub(crate) fn add_unit(&mut self, prog: &Program) -> UnitId {
        let base = UnitBase {
            closures: self.closures.len() as u32,
            classes: self.decl_classes.len() as u32,
        };
        if self.units.last() != Some(&base) {
            self.units.push(base);
        }
        let unit = (self.units.len() - 1) as UnitId;
        let closures = prog.closures.iter().map(|c| UnitFn {
            proto: c.clone(),
            unit,
        });
        self.closures.extend(closures);
        unit
    }

    /// Merge an included program's declarations into the running VM as a new
    /// unit. Returns its `{main}` to execute, and the unit.
    /// `preloaded`: the file was preloaded, and php removed its declarations
    /// of what preloading declared: those are skipped, not redeclared.
    fn install_included(
        &mut self,
        prog: &Program,
        preloaded: bool,
    ) -> Result<(Rc<FunctionProto>, UnitId), Thrown> {
        let cbase = self.decl_classes.len();
        let unit = self.add_unit(prog);
        // functions: skip the re-emitted prelude helpers (the first N); a user
        // function is fatal to redeclare (php semantics).
        for proto in prog.functions.iter().skip(prog.num_prelude_functions) {
            let lc = proto.name.as_bytes().to_ascii_lowercase();
            if self.function_declared(&lc) {
                if preloaded {
                    continue;
                }
                // do_bind_function_error at compile time: E_COMPILE_ERROR at
                // the new declaration.
                let msg = self.redeclare_function_msg(&lc, &proto.name);
                let line = proto.meta.start_line as i64;
                let file = proto.debug.file.as_bytes().to_vec();
                return Err(self.fatal_compile_error_at(
                    &rhp_values::text::bytes(&msg),
                    file,
                    line,
                ));
            }
            let idx = self.functions.len();
            self.functions.push(UnitFn {
                proto: proto.clone(),
                unit,
            });
            self.add_fn_name(lc, idx);
        }
        // classes: a name already in use is not early-bound; redeclaring it is
        // fatal only when its declaration statement runs (`DeclareClass`).
        let top = self.register_decl_classes(prog, unit);
        if preloaded {
            self.skip_preloaded_decls(cbase);
        }
        self.hoist_decl_classes(top)?;
        Ok((prog.main.clone(), unit))
    }

    /// Run an included / eval'd script's `{main}` **in the calling scope**: its
    /// CVs are bound by name to the caller frame's variables (shared cells), so
    /// writes are visible to the caller and reads see the caller's current
    /// values — php's include/eval scope semantics. `$this` / class scope are
    /// forwarded too (an include inside a method can use `$this`).
    ///
    /// php runs it in the executor's own loop: a nested include takes no
    /// native stack.
    fn run_included(
        &mut self,
        main: Rc<FunctionProto>,
        unit: UnitId,
        caller_top: usize,
        kind: &'static str,
    ) -> Result<Value, Thrown> {
        rhp_values::stack::deep(|| self.run_included_here(main, unit, caller_top, kind))
    }

    fn run_included_here(
        &mut self,
        main: Rc<FunctionProto>,
        unit: UnitId,
        caller_top: usize,
        kind: &'static str,
    ) -> Result<Value, Thrown> {
        let mut frame = self.new_frame(main.clone(), unit, 0);
        frame.capture = true;
        frame.rare.make().include = Some((kind, caller_top));
        // (code an internal function runs has no class scope)
        if caller_top + 1 == self.stack.len() {
            frame.defining_class = self.stack[caller_top].defining_class;
            frame.called_class = self.stack[caller_top].called_class;
        }

        // Bind each CV to the caller's same-named variable (shared via a Ref).
        // From the global scope, the included file's variables are the global
        // symbol table's (including the ones it creates).
        let caller_proto = self.stack[caller_top].proto.clone();
        if self.stack[caller_top].global_scope {
            self.bind_global_scope(&mut frame);
        }
        for ci in 0..main.cv_var_names.len() {
            if frame.global_scope {
                break;
            }
            let name = &main.cv_var_names[ci];
            if let Some(caller_ci) = caller_proto.cv_var_names.iter().position(|n| n == name) {
                let rc = self.promote_slot(caller_top, caller_ci as Reg);
                frame.regs[ci] = Value::Ref(rc);
            } else if name.as_bytes() != b"this"
                && !main.superglobals.iter().any(|(r, _)| *r as usize == ci)
            {
                // A variable the caller has no slot for still lives in the
                // caller's scope: the global symbol table at top level (so an
                // included script sees `$argv`), else its by-name table.
                let Err(rc) = self.var_var_slot(caller_top, name.as_bytes()) else {
                    unreachable!("no slot named {name:?} in the caller")
                };
                frame.regs[ci] = Value::Ref(rc);
            }
        }
        self.bind_superglobals(&mut frame);
        let base = self.stack.len();
        self.stack.push(frame);
        let ret = loop {
            match self.run_frames() {
                Ok(v) => break Ok(v),
                Err(thrown) => {
                    let r = if thrown.is_catchable() {
                        self.unwind(thrown, base)
                    } else {
                        self.unwind_exit(thrown, base, false)
                    };
                    match r {
                        Ok(UnwindResult::Caught) => {}
                        Ok(UnwindResult::Escaped(t)) | Err(t) => break Err(t),
                    }
                }
            }
        };
        // php starts an include's statics fresh each time.
        if !self.include_statics.is_empty() {
            self.include_statics.retain(|k, _| k.0 < base);
        }
        ret
    }

    /// php -a's `zend_eval_stringl(code, NULL, name)` under `zend_try`:
    /// the code compiled as `name` and run in the global scope as a
    /// top-level script. A compile error is displayed, an uncaught
    /// throwable reported as a warning, and a fatal error or `exit` only
    /// sets the exit status.
    pub(crate) fn shell_eval_code(&mut self, code: &[u8], name: &str) {
        self.eval_string_ex(code, name, (builtins::E_WARNING, "Warning"));
    }

    /// zend_eval_stringl_ex(code, NULL, name, true) under zend_try: as
    /// [`Vm::shell_eval_code`], an uncaught throwable reported at `level`
    /// (`(type, label)`). At E_ERROR (php-cli's -B/-R/-E) it and a parse
    /// error leave exit status 255. True: a fatal error bailed out.
    pub(crate) fn eval_string_ex(&mut self, code: &[u8], name: &str, level: (i64, &str)) -> bool {
        let fatal = level.0 == builtins::E_ERROR;
        let mark = self.last_error.clone();
        let mut source = b"<?php ".to_vec();
        source.extend_from_slice(code);
        let Some(mut cb) = self.includer.take() else {
            return false;
        };
        let compiled = cb(name, &source);
        self.includer = Some(cb);
        let prog = match compiled {
            Ok(p) => Rc::new(p),
            Err(IncludeError::Parse {
                class,
                message,
                line,
                diags,
            }) => {
                self.emit_parse_diags(name.as_bytes(), &diags);
                self.report_parse_error(class, &message, name, line);
                if fatal {
                    self.sapi.exit_status = 255;
                }
                return false;
            }
            Err(e) => {
                if let Thrown::Exit(code) = self.include_error(e, name, true) {
                    self.sapi.exit_status = code;
                    return true;
                }
                return false;
            }
        };
        self.emit_compile_diags(&prog);
        let mut main_ptr = 0;
        let r = self.install_file(b"", &prog).and_then(|(main, unit)| {
            main_ptr = Rc::as_ptr(&main) as usize;
            self.run_as_primary(main, unit)
        });
        // Each run's statics start fresh (its proto's address may be reused).
        if main_ptr != 0 && !self.statics.is_empty() {
            self.statics.retain(|k, _| k.0 != main_ptr);
        }
        let mut bailed = false;
        if r.is_err() && !self.stack.is_empty() {
            // The global scope survives the unwound frames.
            self.stack.truncate(1);
            self.finished_main = self.stack.pop();
        }
        match r {
            Ok(_) => {}
            Err(Thrown::Exit(code)) => {
                self.sapi.exit_status = code;
                bailed = self.fatal_since(&mark);
            }
            Err(t) => {
                self.report_uncaught_as(t, level.0, level.1);
                if fatal {
                    self.sapi.exit_status = 255;
                }
            }
        }
        if let Some(Thrown::Exit(code)) = self.pending_throw.take() {
            self.sapi.exit_status = code;
        }
        bailed
    }

    /// Whether a fatal error other than `mark` is now the last error: an
    /// `exit` that unwound was php's bailout.
    pub(crate) fn fatal_since(&self, mark: &Option<(i64, Vec<u8>, Vec<u8>, i64)>) -> bool {
        const FATAL: i64 = builtins::E_ERROR
            | builtins::E_CORE_ERROR
            | builtins::E_COMPILE_ERROR
            | builtins::E_USER_ERROR;
        match &self.last_error {
            Some(e) if e.0 & FATAL != 0 => mark.as_ref() != Some(e),
            _ => false,
        }
    }

    /// A loaded file run as the request's next primary script: its `{main}`
    /// replaces the finished one at the bottom of the stack, in the global
    /// scope.
    fn run_as_primary(&mut self, main: Rc<FunctionProto>, unit: UnitId) -> Result<Value, Thrown> {
        let mut frame = self.new_frame(main, unit, 0);
        self.bind_superglobals(&mut frame);
        self.bind_global_scope(&mut frame);
        self.stack.clear();
        self.stack.push(frame);
        self.run_loop()
    }

    /// An include/eval frame that is finishing shares its caller's variables
    /// through the cells bound at entry; a variable it re-bound (`$a = &$b`,
    /// `global $a`, `static $a`) or unset carries that over to the including
    /// scope, as php's shared symbol table does.
    #[inline]
    pub(crate) fn include_writeback(&mut self, frame: &Frame) {
        if let Some(caller) = frame.include_caller() {
            self.free_include_sites(frame);
            self.include_writeback_slow(frame, caller);
        }
    }

    #[inline(never)]
    fn include_writeback_slow(&mut self, frame: &Frame, caller: usize) {
        // In the global scope every variable already is a global symbol-table
        // cell, kept in step as it is re-bound or unset.
        if caller >= self.stack.len() || frame.global_scope {
            return;
        }
        let proto = frame.proto.clone();
        for (ci, name) in proto.cv_var_names.iter().enumerate() {
            if name.as_bytes() == b"this"
                || proto.superglobals.iter().any(|(r, _)| *r as usize == ci)
            {
                continue;
            }
            let Some(slot) = frame.regs.get(ci) else {
                continue;
            };
            let current = match self.var_var_lookup(caller, name.as_bytes()) {
                Some(Ok(cv)) => match &self.stack[caller].regs[cv as usize] {
                    Value::Ref(rc) => Some(rc.clone()),
                    _ => None,
                },
                Some(Err(rc)) => Some(rc),
                None => None,
            };
            match slot {
                Value::Ref(rc) => {
                    if !current.is_some_and(|c| Rc::ptr_eq(&c, rc)) {
                        self.var_var_bind(caller, name.as_bytes(), rc.clone());
                    }
                }
                Value::Undef => self.var_var_unset(caller, name.as_bytes()),
                v => {
                    let cell = Rc::new(RefCell::new(v.clone()));
                    self.var_var_bind(caller, name.as_bytes(), cell);
                }
            }
        }
    }
}

/// Normalize a schemed URL (`scheme://…`) by collapsing `.`/`..`/empty path
/// segments after the scheme, preserving the scheme and any leading `/` of the
/// remainder. Used as the canonical `__FILE__`/`_once` key for phar entries.
fn normalize_url(url: &[u8]) -> Vec<u8> {
    let Some(pos) = url.windows(3).position(|w| w == b"://") else {
        return url.to_vec();
    };
    let (pre, rest) = url.split_at(pos + 3);
    let leading_slash = rest.first() == Some(&b'/');
    let mut segs: Vec<&[u8]> = Vec::new();
    for s in rest.split(|&b| b == b'/') {
        match s {
            b"" | b"." => {}
            b".." => {
                segs.pop();
            }
            x => segs.push(x),
        }
    }
    let mut out = pre.to_vec();
    if leading_slash {
        out.push(b'/');
    }
    out.extend_from_slice(&segs.join(&b"/"[..]));
    out
}
