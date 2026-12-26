<?php
// A named argument can leave out a required one: zend_handle_undef_args
// throws with the call on the trace. A method of an internal class has the
// parameters of its stub.
function t(callable $f): void {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ": ", str_replace(__DIR__ . "/", "", $e->getMessage()), " (", basename($e->getFile()), ":", $e->getLine(), ")
";
        foreach ($e->getTrace() as $i => $f) {
            if (($f["function"] ?? "") === "t") { break; }
            $args = array_map(fn($a) => is_object($a) ? get_class($a) : json_encode(is_string($a) ? basename($a) : $a, JSON_INVALID_UTF8_SUBSTITUTE), $f["args"] ?? []);
            foreach (array_keys($args) as $k) { if (is_string($k)) { $args[$k] = "$k: $args[$k]"; } }
            $name = str_contains($f["function"], "{closure") ? "{closure}" : $f["function"];
            echo "  #$i ", isset($f["line"]) ? "line $f[line]" : "[internal]", " ", $f["class"] ?? "", $f["type"] ?? "", $name, "(", implode(", ", $args), ")
";
        }
    }
}

function f(
    $a,
    $b = 2,
    $c = 3,
) { return func_get_args(); }
class C {
    public function __construct($a = 1, $b = 2) {}
    public function m($a, $b) {}
    public static function s($a, $b) {}
    public function c() { return function ($a, $b) {}; }
    public function __invoke($a, $b) {}
}
class D extends C { public function __construct($a, $b) {} }

t(fn() => f(b: 1));
t(fn() => f(c: 1));
t(fn() => f(1, c: 1));
t(fn() => (new C)->m(b: 1));
t(fn() => C::s(b: 1));
t(fn() => new D(b: 1));
t(fn() => (new C)->c()(b: 1));
t(fn() => (new C)(b: 1));
t(fn() => (function ($a, $b) {})(b: 1));
t(fn() => call_user_func('f', c: 3));
t(fn() => call_user_func('f', 1, c: 3));
t(fn() => call_user_func_array('f', ['b' => 3]));
t(fn() => call_user_func_array([new C, 'm'], ['b' => 3]));
t(fn() => (new ReflectionFunction('f'))->invoke(b: 1));
t(fn() => (new ReflectionClass('D'))->newInstance(b: 1));
t(fn() => (new ReflectionMethod('C', 'm'))->invoke(new C, b: 1));
t(fn() => htmlspecialchars(double_encode: true));
t(fn() => array_slice(offset: 1));
t(fn() => array_slice([1, 2, 3], 1, preserve_keys: true));
t(fn() => (new ArrayObject([1]))->offsetSet(value: 1));
t(fn() => (new ArrayObject([1]))->offsetGet(key: 0));
t(fn() => (new ArrayObject([1]))->offsetGet(k: 0));
t(fn() => (new DateTime('2020-01-01', new DateTimeZone('UTC')))->setTime(minute: 1));
t(fn() => (new DateTime('2020-01-01', new DateTimeZone('UTC')))->setTime(1, minute: 1, microsecond: 3)->format('H:i:s.u'));
