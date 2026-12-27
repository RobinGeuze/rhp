<?php
// What an error handler's exception shows of the builtin whose argument
// conversion raised the diagnostic.
set_error_handler(function ($n, $m) { throw new Exception($m); });
class A { static function f($x) { return 1; } static function g() { return [
    fn() => array_column([[1]], 0.5),
    fn() => range(null, 1),
    fn() => str_replace('a', 'b', null),
    fn() => chunk_split('abc', '1.5'),
    fn() => array_map('self::f', [1]),
    fn() => new SplFixedArray(null),
    fn() => (new SplFixedArray(1))->setSize(null),
    fn() => (new ReflectionClass('stdClass'))->isSubclassOf(null),
    fn() => (new ArrayIterator([1]))->seek(1.5),
    fn() => spl_autoload_register(null, null),
    fn() => Closure::bind(static fn() => 1, new stdClass),
    fn() => (static fn() => 1)->bindTo(new stdClass),
    fn() => (static fn() => 1)->call(new stdClass),
    fn() => (static fn() => 1)->bindTo(1),
    fn() => strlen(null),
]; } }
foreach (A::g() as $i => $f) {
    try { $f(); echo "$i ok\n"; } catch (Throwable $e) {
        echo $i, ' ', $e->getMessage(), "\n";
        foreach ($e->getTrace() as $t) echo '   ', isset($t['line']) ? 'line ' . $t['line'] : 'internal', ' ', $t['class'] ?? '', $t['type'] ?? '', $t['function'][0] == '{' ? '{closure}' : $t['function'], ' ', isset($t['args']) ? count($t['args']) : '-', "\n";
    }
}
