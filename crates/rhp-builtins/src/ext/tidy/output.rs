//! tidy's output handler `ob_tidyhandler` and the setting
//! `tidy.clean_output`, which starts it with the request or at run time.

use std::cell::Cell;

use rhp_values::{conv, Value};

use super::{sys, Doc};
use crate::module::{OutputHandlerAlias, OutputHandlerCtx};
use crate::{Host, ObCall, Thrown};

const OUTPUT_START: i64 = 0x01;
const OUTPUT_FINAL: i64 = 0x08;
/// `PHP_OUTPUT_WRITTEN` and `PHP_OUTPUT_SENT`, of php_output_get_status().
const STATUS_WRITTEN: i64 = 0x04;
const STATUS_SENT: i64 = 0x08;

const HANDLER_NAME: &str = "ob_tidyhandler";

thread_local! {
    /// `TG(clean_output)`
    static CLEAN_OUTPUT: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn reset_state() {
    CLEAN_OUTPUT.set(false);
}

pub(crate) const OUTPUT_HANDLERS: &[OutputHandlerAlias] = &[OutputHandlerAlias {
    name: HANDLER_NAME,
    func: output_handler,
    conflicts: &[],
    init: Some(handler_init),
}];

/// `php_tidy_output_handler_init`
fn handler_init(chunk_size: usize) -> Result<(), &'static str> {
    // tidy does not support iterative/cumulative parsing, so chunk-sized
    // output handler is not possible
    if chunk_size != 0 {
        return Err("Cannot use a chunk size for ob_tidyhandler");
    }
    CLEAN_OUTPUT.set(true);
    Ok(())
}

/// `php_tidy_output_handler`
fn output_handler(host: &mut dyn Host, cx: &mut OutputHandlerCtx) -> bool {
    let whole = OUTPUT_START | OUTPUT_FINAL;
    if !CLEAN_OUTPUT.get() || cx.op & whole != whole {
        return false;
    }
    if u32::try_from(cx.input.len()).is_err() {
        cx.diags
            .push((crate::E_WARNING, b"Input string is too long".to_vec()));
        return false;
    }
    let (doc, diag) = Doc::create(host);
    cx.diags.extend(diag);
    if !doc.parse_quietly(cx.input) || unsafe { sys::tidyCleanAndRepair(doc.doc) } < 0 {
        return false;
    }
    cx.out = doc.save().text().to_vec();
    true
}

/// `php_tidy_clean_output_start`
fn clean_output_start(host: &mut dyn Host) -> Result<(), Thrown> {
    if CLEAN_OUTPUT.get() {
        host.output_control(ObCall::StartInternal {
            name: HANDLER_NAME,
            func: output_handler,
            chunk_size: 0,
        })?;
    }
    Ok(())
}

/// `PHP_RINIT_FUNCTION(tidy)`
pub(crate) fn request_startup(host: &mut dyn Host) -> Result<(), Thrown> {
    let on = host.ini_get(b"tidy.clean_output").unwrap_or_default();
    CLEAN_OUTPUT.set(crate::main::ini::ini_parse_bool(&on));
    clean_output_start(host)
}

/// `php_tidy_set_clean_output` at run time: whether the value is accepted.
pub(crate) fn ini_update(
    host: &mut dyn Host,
    name: &[u8],
    v: &[u8],
    func: &str,
) -> Result<bool, Thrown> {
    if name != b"tidy.clean_output" {
        return Ok(true);
    }
    let value = crate::main::ini::ini_parse_bool(v);
    let status = conv::to_int(&host.output_control(ObCall::Status)?);
    let refused = if value && status & STATUS_WRITTEN != 0 {
        "Cannot enable tidy.clean_output - there has already been output"
    } else if status & STATUS_SENT != 0 {
        "Cannot change tidy.clean_output - headers already sent"
    } else {
        CLEAN_OUTPUT.set(value);
        if value && !started(host)? {
            clean_output_start(host)?;
        }
        return Ok(true);
    };
    crate::warn(host, func, refused)?;
    Ok(false)
}

/// `php_output_handler_started`
fn started(host: &mut dyn Host) -> Result<bool, Thrown> {
    Ok(match host.output_control(ObCall::ListHandlers)? {
        Value::Array(a) => a
            .iter()
            .any(|(_, v)| conv::to_str(v) == HANDLER_NAME.as_bytes()),
        _ => false,
    })
}
