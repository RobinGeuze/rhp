use super::*;

/// What is put off, the first to do first.
fn put_off_now() -> Vec<Due> {
    let mut due = Vec::new();
    take_put_off(|d| due.push(d));
    due.reverse();
    due
}

fn freed(id: u32) -> Due {
    Due::Handle { id, freed: true }
}

#[test]
fn a_freed_handle_is_the_next_one() {
    reset_object_ids();
    let ids: Vec<u32> = (0..3).map(|_| alloc_object_id()).collect();
    assert_eq!(ids, [1, 2, 3]);
    release_object_id(1);
    release_object_id(3);
    // Handle 0 and one never given out are ignored.
    release_object_id(0);
    release_object_id(9);
    assert_eq!(
        [alloc_object_id(), alloc_object_id(), alloc_object_id()],
        [3, 1, 4]
    );
}

#[test]
fn handles_wait_behind_what_is_put_off() {
    reset_object_ids();
    for _ in 0..5 {
        alloc_object_id();
    }
    let object = 0x10 as *const ();
    let listed = |id| Due::Handle { id, freed: false };
    put_off(&[listed(2), Due::Object(object), listed(4)]);
    assert!(any_put_off());
    // One that is listed keeps its place, another goes to the end.
    release_object_id(4);
    release_object_id(2);
    release_object_id(5);
    assert_eq!(alloc_object_id(), 6);
    assert_eq!(
        put_off_now(),
        [freed(2), Due::Object(object), freed(4), freed(5)]
    );
    assert!(!any_put_off());
    // From now on at once again.
    release_object_id(3);
    assert_eq!(alloc_object_id(), 3);
}

#[test]
fn no_reuse_outlives_what_is_put_off() {
    reset_object_ids();
    let id = alloc_object_id();
    stop_object_id_reuse();
    put_off(&[Due::Handle { id, freed: false }]);
    release_object_id(id);
    assert_eq!(put_off_now(), [freed(id)]);
    release_object_id(id);
    assert_eq!(alloc_object_id(), 2);
    reset_object_ids();
}
