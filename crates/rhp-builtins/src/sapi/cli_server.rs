//! sapi/cli/php_cli_server.c: the built-in web server's SAPI module
//! (`cli-server`), its `server_additional_functions` and the `cli_server`
//! module (the `cli_server.color` directive).

use rhp_values::{ArrayKey, PhpArray, Thrown, Value};

use crate::module::no_state;
use crate::sapi::SapiDef;
use crate::sapi::{cgi, cli};
use crate::{Host, NativeFn};

/// php -S: its additional functions and the `cli_server` module, which has
/// none of its own.
pub(crate) static SAPI: SapiDef = SapiDef {
    name: "cli-server",
    functions: FUNCTIONS,
    module: Some(("cli_server", &[])),
    command_line: true,
    reset: no_state,
};

/// `server_additional_functions`, in its order.
const FUNCTIONS: &[(&str, NativeFn)] = &[
    ("cli_set_process_title", cli::fn_cli_set_process_title),
    ("cli_get_process_title", cli::fn_cli_get_process_title),
    ("apache_request_headers", fn_apache_request_headers),
    ("apache_response_headers", cgi::fn_apache_response_headers),
    ("getallheaders", fn_apache_request_headers),
];

/// A copy of the request's header table: every key is a string, also "123".
fn fn_apache_request_headers(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    let mut a = PhpArray::new();
    for (k, v) in host.request_headers() {
        a.insert(ArrayKey::Str(k.as_slice().into()), Value::str(v));
    }
    Ok(Value::Array(a))
}
