use super::*;
use crate::test_support::TestHost;

#[test]
fn codes_are_positions() {
    assert_eq!(Code::None as i64, 1);
    assert_eq!(Code::OpenFailed as i64, 21);
    assert_eq!(Code::OpenFailed.name(), "OpenFailed");
    assert_eq!(Code::UserspaceCallFailed as usize, CASE_NAMES.len());
    assert_eq!(Code::UserspaceCallFailed.name(), "UserspaceCallFailed");
}

fn err(msg: &str) -> StreamError {
    StreamError::warning(Code::Generic, NO_WRAPPER, msg)
}

fn wait_messages() -> Vec<Vec<u8>> {
    abort().into_iter().map(|e| e.message).collect()
}

#[test]
fn levels_nest() {
    reset_state();
    let mut h = TestHost::new();
    push(err("outer"));
    enter_level(true);
    assert!(!pending());
    // no operation: its error is the outer one's
    push(err("inner"));
    end(&mut h, "opendir").unwrap();
    assert!(!pending() && h.diags.is_empty());
    // an operation reports its own
    push(err("own"));
    end(&mut h, "fread").unwrap();
    assert_eq!(h.diags, ["Warning: fread(): own"]);
    leave();
    assert_eq!(wait_messages(), [b"outer".to_vec(), b"inner".to_vec()]);
}

#[test]
fn a_refused_operation_adds_to_its_parent() {
    reset_state();
    let mut h = TestHost::new();
    for _ in 0..MAX_DEPTH {
        enter_level(true);
    }
    push(err("deep"));
    end(&mut h, "fread").unwrap();
    assert!(h.diags.is_empty());
    leave();
    assert_eq!(wait_messages(), [b"deep".to_vec()]);
    reset_state();
}
