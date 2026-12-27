//! Small helpers shared by the compiler's modules.

use rhp_values::Thrown;

use crate::Builtins;

/// `dirname()` of a path, matching PHP for the file paths `__FILE__` yields:
/// no slash → ".", a single leading slash → "/", else everything before the
/// last slash.
pub(crate) fn dirname(builtins: &Builtins, path: &[u8]) -> Vec<u8> {
    match path.iter().rposition(|&b| b == b'/') {
        // php (zend_compile `__DIR__`): a "." directory — "Command line
        // code", "Standard input code" — becomes the working directory.
        None => (builtins.cwd)().unwrap_or_else(|| b".".to_vec()),
        Some(0) => b"/".to_vec(),
        Some(i) => path[..i].to_vec(),
    }
}

/// A php compile-time fatal error (E_COMPILE_ERROR) at `line`.
/// The error unwinds the compile (php bails out at the first one); the
/// compile entry point reports it at `line` (see `crate::compile_error_line`).
pub(crate) fn compile_error(msg: impl Into<String>, line: u32) -> Thrown {
    crate::set_compile_error_line(line);
    Thrown::error("CompileError", msg)
}

/// is_this_fetch: `$this` (also `${'this'}`).
pub(crate) fn is_this(e: &crate::parse::cst::Expression) -> bool {
    use crate::parse::cst::{Expression, Variable};
    match e {
        Expression::Variable(Variable::Direct(d)) => strip_dollar(d.name) == b"this",
        Expression::Variable(Variable::Indirect(iv)) => is_this_name(iv),
        _ => false,
    }
}

/// `${'this'}`.
pub(crate) fn is_this_name(iv: &crate::parse::cst::IndirectVariable) -> bool {
    use crate::parse::cst::{Expression, Literal};
    matches!(
        iv.expression,
        Expression::Literal(Literal::String(s)) if s.value == Some(&b"this"[..])
    )
}

pub(crate) fn reassign_this(line: u32) -> Thrown {
    compile_error("Cannot re-assign $this", line)
}

pub(crate) fn strip_dollar(name: &[u8]) -> &[u8] {
    name.strip_prefix(b"$").unwrap_or(name)
}

/// PHP's superglobals, available in every scope without `global`.
pub(crate) fn is_superglobal(name: &[u8]) -> bool {
    matches!(
        name,
        b"GLOBALS"
            | b"_SERVER"
            | b"_GET"
            | b"_POST"
            | b"_REQUEST"
            | b"_SESSION"
            | b"_ENV"
            | b"_COOKIE"
            | b"_FILES"
    )
}

/// `e` without enclosing parentheses (php's AST has none).
pub(crate) fn unparen<'a>(
    mut e: &'a crate::parse::cst::Expression<'a>,
) -> &'a crate::parse::cst::Expression<'a> {
    while let crate::parse::cst::Expression::Parenthesized(p) = e {
        e = p.expression;
    }
    e
}
