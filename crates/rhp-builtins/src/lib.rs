//! php's builtin functions, constants and prelude classes, and the narrow
//! [`Host`] interface the interpreter exposes to them.
//!
//! Builtins operate on owned `Value`s only — they never touch the arena/AST,
//! so this crate depends on `rhp-values` and `rhp-bytecode` (the stub
//! signatures), plus the C libraries it links, never on the compiler or the
//! VM (no dependency cycle).
//! The interpreter talks back through [`Host`].
//!
//! Files follow php-src (docs/design/builtins-layout.md): `zend/`, `main/`,
//! `ext/<name>/` and `sapi/` hold what php-src keeps in the directory of
//! that name, one Rust file per php-src file. `registry.rs` builds the
//! function and constant tables, `host.rs` is the [`Host`] trait and
//! `diag.rs` the diagnostics helpers; this file re-exports the crate's API.

// `main` is php-src's main/, not a binary's entry point.
#![allow(special_module_name)]

use rhp_values::ops::deref;

pub use rhp_values::Thrown;

mod diag;
mod host;
pub mod main;
pub(crate) mod module;
pub(crate) mod registry;
pub mod version;
pub mod zend;

pub(crate) use diag::url_refused;
pub use diag::{
    deprecated, deprecated_function, flush_stream_diags, locate_for_open, locate_url, notice,
    open_failed, warn, NO_SUITABLE_WRAPPER,
};
pub use ext::pcre;
pub use ext::phar::{
    compiled as phar_compiled, find_in_include_path as phar_find_in_include_path,
    included as phar_included, Compiled as PharCompiled,
};
/// php -a's shell (readline_cli.c) and php-cli's write hook into it.
pub use ext::readline::cli::{
    shell_output as readline_shell_output, shell_run as readline_shell_run,
};
pub use ext::session::upload_progress::Progress as UploadProgress;
pub use ext::simplexml::is_sxe_object;
pub use ext::spl::plain::{find as plain_method, PlainMethod};
pub use ext::standard::basic_functions::highlight_stdin;
pub use ext::standard::ftp_fopen_wrapper::strtol;
pub use ext::standard::http_fopen_wrapper;
pub use ext::standard::php_fopen_wrapper::output_stream;
pub use ext::standard::streamsfuncs::chunk_size as stream_chunk_size;
/// `error_log = syslog` (main/php_syslog.c).
pub use ext::standard::syslog::{error_priority as syslog_error_priority, php_syslog};
pub use host::NotCallable;
pub use host::{
    host_compare, host_loose_eq, Host, MagicFetch, ObCall, ScopeVar, StreamKind, StreamMeta,
    UnserProp, WrapperRestore,
};
pub use main::streams::{StatInfo, StreamWrapper, WrapperReg};
pub use registry::{
    before_failed_zpp, before_zpp, builtin_constant_deprecation, class_constant_deprecation,
    class_rank, constant_deprecation, constant_table, constants, ct_constant, functions,
    is_refused, lookup, lookup_lc, native_function, native_resource_dtor, object_freed, prelude,
    prelude_flags, registry, reset_request_state, sapi_function_module, stream_wrappers, Builtin,
    ConstantTable, NativeFn,
};
pub(crate) use registry::{register, register_helpers, Registry};
/// php-cli's informational modes (`-m`, `--ri`, `--ini`, `--ini=diff`).
pub use sapi::cli::{ext_info_text, ini_config_text, ini_diff_text, modules_text};
pub use sapi::ps_title::save_ps_args;

pub use ext::pcntl::{dispatch as pcntl_dispatch, interrupt_pending as pcntl_interrupt_pending};
/// pcntl's asynchronous signal delivery: the VM polls
/// [`pcntl_interrupt_pending`] between instructions and, when set, calls
/// [`pcntl_dispatch`] to run the queued PHP signal handlers.
pub use ext::standard::basic_functions::run_tick_functions;

/// The output handlers that settings start with the request.
pub fn output_handlers_startup(host: &mut dyn Host) -> Result<(), Thrown> {
    ext::zlib::output::request_startup(host)?;
    ext::tidy::output::request_startup(host)
}

#[rustfmt::skip]
mod class_modules;
#[rustfmt::skip]
mod const_modules;
#[rustfmt::skip]
mod func_modules;
mod ext;
pub use ext::soap;
mod sapi;

#[cfg(test)]
mod test_support;

// php's error levels, for the builtins and the VM.
pub use rhp_values::{
    E_ALL, E_COMPILE_ERROR, E_COMPILE_WARNING, E_CORE_ERROR, E_CORE_WARNING, E_DEPRECATED, E_ERROR,
    E_NOTICE, E_PARSE, E_RECOVERABLE_ERROR, E_STRICT, E_USER_DEPRECATED, E_USER_ERROR,
    E_USER_NOTICE, E_USER_WARNING, E_WARNING,
};

pub use ext::standard::basic_functions::{apply_env_overrides, env_overrides};
pub use zend::zpp::{zval_type_name, zval_type_name_by, zval_value_name, zval_value_name_by};

/// The php version this engine reports (`PHP_VERSION`).
pub const PHP_VERSION: &str = version::PHP_VERSION;

/// A directive's current value: `None` = unknown directive, `Some(None)` =
/// registered with a null value.
pub fn ini_value(name: &[u8]) -> Option<Option<Vec<u8>>> {
    main::ini::ini_value(name)
}

pub use main::ini::ini_generation;

/// C `atol` (php's ZEND_ATOL): leading blanks, sign, digits; saturating.
pub fn c_atol(s: &[u8]) -> i64 {
    main::ini::c_atol(s)
}

/// C `atoi`: [`c_atol`] cut to 32 bits.
pub fn c_atoi(s: &[u8]) -> i32 {
    main::ini::c_atoi(s)
}

/// `zend_ini_parse_bool`: "true", "yes", "on" (any case), else atoi != 0.
pub fn ini_parse_bool(v: &[u8]) -> bool {
    main::ini::ini_parse_bool(v)
}

/// `zend_ini_parse_quantity`: `8M` → 8388608.
pub fn ini_parse_quantity(s: &[u8]) -> i64 {
    main::ini::ini_parse_quantity(s)
}

/// A directive's startup value (`-d`, else the SAPI's or the built-in
/// default): what php's PHP_INI_SYSTEM directives keep. `None` = unknown.
pub fn ini_startup_value(name: &[u8]) -> Option<Vec<u8>> {
    main::ini::ini_default_value(name).map(Option::unwrap_or_default)
}

pub use ext::opcache::{
    accel_log_dest, accel_log_line, asctime_local, preload_user_check, take_accel_log,
};

/// A startup ini setting (`php -d name=value`): any registered directive,
/// applied to the engine state it drives (precision, ...). Unknown names are
/// ignored. Call after [`reset_request_state`].
pub fn ini_startup_set(name: &[u8], value: &[u8]) {
    main::ini::config_define(name, value);
    main::ini::ini_startup(name, value);
}

/// The short_open_tag ini: whether `<?` opens PHP code.
pub use ext::tokenizer::lexer::short_tags as short_open_tag;
pub use main::ini::{config_load_file, config_set_opened_path, config_set_scanned_files};

pub use main::ini::{apply_memory_limits, take_shutdown_diagnostics, take_startup_diagnostics};
pub use module::{output_handler_alias, OutputHandlerAlias, OutputHandlerCtx, OutputHandlerFn};

/// zend_activate_modules: the modules' RINIT that act at request start
/// (ext/session's session.auto_start). The VM calls it once the built-in
/// classes exist, before the script runs.
pub fn request_activate(host: &mut dyn Host) -> Result<(), Thrown> {
    ext::session::rinit(host)
}

/// zend_deactivate_modules: the modules' RSHUTDOWN that run code
/// (ext/session writes and closes its session). The VM calls it after the
/// output buffers were flushed.
pub fn request_deactivate(host: &mut dyn Host) -> Result<(), Thrown> {
    let r = ext::session::rshutdown(host);
    ext::standard::rshutdown(host);
    ext::phar::rshutdown();
    r
}
