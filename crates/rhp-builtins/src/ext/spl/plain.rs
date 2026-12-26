//! Methods that the engine runs without a frame of their own when there is
//! nothing to say about the call: what `$it->next()` or `$queue->push($v)`
//! does with a class of this extension most of the time.
//!
//! The declaration in the prelude stays what the method is. A function here
//! is for a call that fits it (the engine has looked at the arguments), and
//! **looks first**: a warning, an exception, a conversion, a call of the
//! program's code, a released array or object, or memory for a larger table
//! (which may be too much, with the method on the trace) is the
//! declaration's business, and the function returns `None` with nothing done.

use rhp_values::{ObjectHandle, Value};

use crate::Host;

/// The method of `$this` for as many arguments as it is listed with. An
/// argument that it keeps is taken from its place.
pub type Run = fn(&mut dyn Host, &ObjectHandle, &mut [Value]) -> Option<Value>;

pub struct PlainMethod {
    /// The class that declares it, and its name there.
    pub(super) class: &'static str,
    pub(super) name: &'static str,
    pub argc: u16,
    pub run: Run,
}

pub(super) const fn method(
    class: &'static str,
    name: &'static str,
    argc: u16,
    run: Run,
) -> PlainMethod {
    PlainMethod {
        class,
        name,
        argc,
        run,
    }
}

/// The method `name` declared by the prelude's class `class`.
pub fn find(class: &[u8], name: &[u8]) -> Option<&'static PlainMethod> {
    [
        super::array::PLAIN,
        super::dllist::PLAIN,
        super::observer::PLAIN,
        super::heap::PLAIN,
        super::fixedarray::PLAIN,
    ]
    .into_iter()
    .flatten()
    .find(|m| m.class.as_bytes() == class && m.name.as_bytes() == name)
}
