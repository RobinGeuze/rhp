use super::*;

fn arena(fiber: bool) -> Arena {
    Arena::new(rhp_values::mem::state(), fiber)
}

/// `n` registers holding strings, as a frame has them.
fn file(a: &mut Arena, n: usize) -> Regs {
    let p = a.alloc(n);
    for i in 0..n {
        unsafe { p.as_ptr().add(i).write(Value::str(vec![b'x'; i % 40])) };
    }
    unsafe { Regs::in_arena(p, n) }
}

#[test]
fn registers_come_back_in_order_over_chunk_ends() {
    let mut a = arena(true);
    for _ in 0..3 {
        let mut files = Vec::new();
        for i in 0..200 {
            files.push(file(&mut a, 1 + (i * 37) % 900));
        }
        files.push(file(&mut a, 3 * CHUNK));
        assert!(a.used > 5);
        while let Some(mut f) = files.pop() {
            assert!(f.borrowed());
            let (p, n) = (f.base(), f.len());
            assert!(f
                .iter()
                .enumerate()
                .all(|(i, v)| { matches!(v, Value::Str(s) if s.len() == i % 40) }));
            if n % 2 == 0 {
                f.detach(rhp_values::mem::state());
                assert!(!f.borrowed() && f.len() == n);
                a.release(p);
                assert!(matches!(&f[n - 1], Value::Str(s) if s.len() == (n - 1) % 40));
            } else {
                drop(f);
                a.release(p);
            }
        }
        assert_eq!(a.used, 1);
        assert_eq!(a.top, a.base);
        assert!(a.chunks.len() <= 2);
    }
}

#[test]
fn several_frames_go_at_once() {
    let mut a = arena(false);
    let keep = file(&mut a, 10);
    let from = a.top;
    let mut files: Vec<_> = (0..50).map(|_| file(&mut a, 1500)).collect();
    let mid = files[25].base();
    files.truncate(25);
    a.release_to(mid);
    assert_eq!(a.top, mid);
    files.clear();
    a.release_to(from);
    assert_eq!((a.top, a.used), (from, 1));
    assert_eq!(keep.len(), 10);
}

#[test]
fn an_allocation_is_handed_on() {
    let mut r = Regs::from(vec![Value::Int(1), Value::str(b"a".to_vec())]);
    assert!(!r.borrowed());
    let v = r.take_vec();
    assert_eq!(v.len(), 2);
    assert!(r.is_empty());
}
