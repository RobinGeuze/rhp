<?php
// The failed write names the callable: a first-class callable by what it wraps.
namespace N;
ob_start();
set_error_handler(function ($n, $m) { echo "[$n] ", preg_replace('/\(path: .*?\)/', '(path)', $m), "\n"; });
class W {
    static function sw($i, $d) { return false; }
    function w($i, $d) { return false; }
    function __invoke($i, $d) { return false; }
    function mk() { return fn($i, $d) => false; }
}
class W2 extends W {}
function fw($i, $d) { return false; }
$w = new W2;
$cbs = ['name' => 'N\fw', 'array' => [$w, 'w'], 'invokable' => $w, 'closure' => $w->mk(),
    'fw(...)' => fw(...), 'w->w(...)' => $w->w(...), 'W2::sw(...)' => W2::sw(...), 'w(...)' => $w(...),
    'fromCallable' => \Closure::fromCallable([$w, 'w'])];
$t = fn() => true;
foreach ($cbs as $name => $cb) {
    foreach ([0, 1] as $lazy) {
        echo "$name $lazy: ";
        ini_set('session.lazy_write', $lazy);
        session_set_save_handler($t, $t, fn($i) => '', $lazy ? $t : $cb, $t, $t, fn() => 'id', $t, $lazy ? $cb : $t);
        session_id('x');
        session_start();
        session_write_close();
        echo "\n";
    }
}
foreach (['99999999999999999999.5', '1234567890123456789.55', '1.5', '0.00000000000000000001', '1e30', '9223372036854775808', '-1'] as $v) {
    var_dump(ini_set('session.cookie_lifetime', $v));
}
