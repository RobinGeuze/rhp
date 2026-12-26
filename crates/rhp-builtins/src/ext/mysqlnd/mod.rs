//! ext/mysqlnd: the MySQL native driver, ported from php's C. It speaks the
//! protocol for ext/mysqli and ext/pdo_mysql and has no functions of its
//! own. One file per C file; docs/design/mysql.md is the map.

mod alloc;
pub(crate) mod auth;
pub(crate) mod charset;
pub(crate) mod commands;
pub(crate) mod connection;
// The C's header, whole.
#[allow(dead_code)]
pub(crate) mod enum_n_def;
mod loaddata;
mod protocol_frame_codec;
pub(crate) mod ps;
pub(crate) mod ps_codec;
pub(crate) mod result;
pub(crate) mod result_meta;
pub(crate) mod statistics;
pub(crate) mod structs;
// One name for each statistic; the commands' are counted by offset.
#[allow(dead_code)]
pub(crate) mod tables;
mod vio;
pub(crate) mod wireprotocol;

use std::cell::RefCell;

use crate::main::ini::{c_atol, ini_generation, ini_parse_bool, ini_parse_quantity, ini_value};

/// `ZEND_BEGIN_MODULE_GLOBALS(mysqlnd)`: the ini settings the driver reads.
#[derive(Clone, Default)]
pub(crate) struct Globals {
    pub(crate) net_cmd_buffer_size: u32,
    pub(crate) net_read_buffer_size: u32,
    pub(crate) net_read_timeout: u32,
    pub(crate) mempool_default_size: usize,
    pub(crate) sha256_server_public_key: Option<Vec<u8>>,
}

thread_local! {
    /// The settings, and [`ini_generation`] when they were read.
    static GLOBALS: RefCell<Option<(u64, Globals)>> = const { RefCell::new(None) };
}

/// `MYSQLND_G`.
pub(crate) fn globals() -> Globals {
    GLOBALS.with(|g| {
        let mut g = g.borrow_mut();
        let generation = ini_generation();
        match &*g {
            Some((n, globals)) if *n == generation => globals.clone(),
            _ => {
                let globals = read_globals();
                *g = Some((generation, globals.clone()));
                globals
            }
        }
    })
}

fn read_globals() -> Globals {
    let value = |name: &str| ini_value(name.as_bytes()).flatten().unwrap_or_default();
    let int = |name: &str| ini_parse_quantity(&value(name));
    statistics::set_collect_statistics(ini_parse_bool(&value("mysqlnd.collect_statistics")));
    alloc::set_collect_memory_statistics(ini_parse_bool(&value(
        "mysqlnd.collect_memory_statistics",
    )));
    Globals {
        net_cmd_buffer_size: c_atol(&value("mysqlnd.net_cmd_buffer_size")) as u32,
        net_read_buffer_size: int("mysqlnd.net_read_buffer_size") as u32,
        net_read_timeout: int("mysqlnd.net_read_timeout") as u32,
        mempool_default_size: int("mysqlnd.mempool_default_size").clamp(0, 1 << 30) as usize,
        sha256_server_public_key: ini_value(b"mysqlnd.sha256_server_public_key").flatten(),
    }
}

/// OnUpdateNetCmdBufferSize: whether the directive takes the value.
pub(crate) fn net_cmd_buffer_size_allowed(v: &[u8]) -> bool {
    c_atol(v) >= enum_n_def::MYSQLND_NET_CMD_BUFFER_MIN_SIZE as i64
}

/// PHP_MINFO_FUNCTION(mysqlnd)
pub(crate) fn info_rows() -> Vec<(&'static str, String)> {
    let on = |v: bool| if v { "Yes" } else { "No" };
    let value = |name: &str| ini_value(name.as_bytes()).flatten().unwrap_or_default();
    let int = |name: &str| ini_parse_quantity(&value(name)).to_string();
    vec![
        ("mysqlnd", "enabled".into()),
        ("Version", connection::mysqlnd_get_client_info()),
        ("Compression", "supported".into()),
        ("core SSL", "supported".into()),
        ("extended SSL", "supported".into()),
        ("Command buffer size", int("mysqlnd.net_cmd_buffer_size")),
        ("Read buffer size", int("mysqlnd.net_read_buffer_size")),
        ("Read timeout", int("mysqlnd.net_read_timeout")),
        (
            "Collecting statistics",
            on(ini_parse_bool(&value("mysqlnd.collect_statistics"))).into(),
        ),
        (
            "Collecting memory statistics",
            on(ini_parse_bool(&value("mysqlnd.collect_memory_statistics"))).into(),
        ),
        ("Tracing", "n/a".into()),
        ("Loaded plugins", LOADED_PLUGINS.join(",")),
        ("API Extensions", "mysqli,pdo_mysql".into()),
    ]
}

/// The plugins of `mysqlnd_register_builtin_authentication_plugins` and the
/// two of mysqlnd_library_init.
const LOADED_PLUGINS: [&str; 6] = [
    "mysqlnd",
    "debug_trace",
    "auth_plugin_mysql_native_password",
    "auth_plugin_mysql_clear_password",
    "auth_plugin_caching_sha2_password",
    "auth_plugin_sha256_password",
];
