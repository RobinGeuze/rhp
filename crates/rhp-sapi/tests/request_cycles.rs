//! What a request leaves in reference cycles goes with the request: a
//! server thread's memory stays level (php frees the whole request heap).

use rhp_sapi::{CaptureSapi, CountingAlloc, Outcome, Request, RequestInfo, Script};
use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicIsize, Ordering};

/// [`CountingAlloc`], and the bytes alive in the process.
struct Live;

static LIVE: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Live {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        unsafe { CountingAlloc.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        unsafe { CountingAlloc.dealloc(p, l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        unsafe { CountingAlloc.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        LIVE.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
        unsafe { CountingAlloc.realloc(p, l, n) }
    }
}

#[global_allocator]
static ALLOC: Live = Live;

const BIG: isize = 200_000;

fn run(code: &str) {
    let req = Request {
        info: Some(RequestInfo {
            method: Some(b"GET".to_vec()),
            response_code: 200,
            ..Default::default()
        }),
        ..Request::new(Script::Code(format!(
            "class O {{ public $s; public $d; }}\n{code}\n$o->d = str_repeat('x', {BIG}); echo 'ok';"
        )))
    };
    let (outcome, cap) = CaptureSapi::web("embed-test").run(req);
    let body = String::from_utf8_lossy(&cap.stdout).into_owned();
    assert_eq!((outcome, &body[..]), (Outcome::Exit(0), "ok"), "{code}");
}

// (one test: the counter is the process's)
#[test]
fn cycles_go_with_their_request() {
    let cases = [
        "$o = new O; $o->s = $o;",
        "class D { public $s; public $d; function __destruct() {} } $o = new D; $o->s = $o;",
        "$o = new O; $a = [1]; $a[] = &$a; $a[] = $o;",
        "$o = new O; $o->s = function () use (&$o) { return $o; };",
        "$o = new O; $f = function () use (&$f, $o) { static $z; $z = $o; }; $f();",
        "class S { static $x; } $o = S::$x = new O; S::$x->s = S::$x;",
        "function f() { static $o; $o = new O; $o->s = $o; return $o; } $o = f();",
        "function g($o) { yield 1; yield $o; } $o = new O; $o->s = g($o); $o->s->current();",
        "$o = new O; $o->s = new WeakMap; $o->s[$o] = $o;",
        "$o = new O; $o->s = new ArrayObject; $o->s['x'] = $o;",
        "$o = new O; $o->s = stream_context_create(['x' => ['y' => $o]]);",
        "$o = new O; $o->s = $o; set_error_handler(function () use ($o) {});",
        "$o = new O; $o->s = new Fiber(function () use ($o) { Fiber::suspend($o); }); $o->s->start();",
        "class E extends DOMElement { public $x; } $o = new O; $o->s = new E('a'); $o->s->x = $o;",
        // (no cycle: a filter's buckets)
        "$o = new O; class F extends php_user_filter { function filter($in, $out, &$n, $end): int {
            while ($b = stream_bucket_make_writeable($in)) {
                $n += $b->datalen;
                stream_bucket_append($out, stream_bucket_new($this->stream, strrev($b->data)));
            }
            return PSFS_PASS_ON;
        } }
        stream_filter_register('f', 'F');
        $f = fopen('php://memory', 'w+'); stream_filter_append($f, 'f', STREAM_FILTER_WRITE);
        for ($i = 0; $i < 20; $i++) { fwrite($f, str_repeat('y', 60000)); }",
    ];
    for code in cases {
        // caches fill in the first ones
        for _ in 0..3 {
            run(code);
        }
        let before = LIVE.load(Ordering::Relaxed);
        for _ in 0..5 {
            run(code);
        }
        let grown = LIVE.load(Ordering::Relaxed) - before;
        assert!(grown < BIG, "{grown} bytes left by 5 requests: {code}");
    }
}
