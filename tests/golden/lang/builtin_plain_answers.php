<?php
// What strlen(), count(), ord() and the is_*() checks answer without a call, and
// what they leave to one: references, undefined variables, objects, null.
class Cnt implements Countable { function __construct(public $n) {} function count(): int { echo "count()"; return $this->n; } }
class Str { function __toString() { echo "str()"; return "four"; } }
function show($label, $f) {
    try { $r = $f(); echo $label, ' => ', var_export($r, true), "\n"; }
    catch (Throwable $e) { echo $label, ' => ', get_class($e), ': ', $e->getMessage(), ' @', $e->getLine(), "\n"; }
}
set_error_handler(function ($n, $m, $f, $l) { echo "[$m @$l]"; return true; });
$values = ['null' => null, 'true' => true, 'int' => 12, 'float' => 1.5, '""' => '', 'a' => 'a', 'abc' => 'abc',
    '[]' => [], '[1,[2]]' => [1, [2]], 'Countable' => new Cnt(7), 'Stringable' => new Str, 'stdClass' => new stdClass, 'Closure' => fn() => 1];
foreach ($values as $k => $v) {
    echo "== $k\n";
    // The same call sites meet every kind of value.
    show('strlen', fn() => strlen($v));
    show('count', fn() => count($v));
    show('count(,1)', fn() => count($v, COUNT_RECURSIVE));
    show('ord', fn() => ord($v));
    echo json_encode([is_array($v), is_string($v), is_int($v), is_bool($v), is_float($v), is_null($v), is_scalar($v), is_object($v)]), "\n";
    // Through a reference, and out of a temporary.
    $r = &$v;
    show('ref strlen', fn() => strlen($r));
    show('ref', function () use (&$r) { return [is_array($r), is_null($r), count((array) $r)]; });
    show('temporary', fn() => [is_string((fn() => $v)()), is_null([$v][0])]);
    unset($r);
}
function undefined($which) {
    switch ($which) {
        case 0: return strlen($nope);
        case 1: return count($nope);
        case 2: return is_null($nope);
        case 3: return is_array($nope);
        case 4: return ord($nope);
        case 5: return is_scalar($nope);
        case 6: return is_null($nope['k']);
        case 7: return is_string($GLOBALS['nope']);
    }
}
for ($i = 0; $i < 8; $i++) show("undefined $i", fn() => undefined($i));
set_error_handler(function ($n, $m) { throw new Exception("handler: $m"); });
foreach ([0, 2, 3, 4, 5, 6, 7] as $i) show("throwing $i", fn() => undefined($i));
show('throwing strlen(null)', fn() => strlen(null));
show('throwing ord("")', fn() => ord(''));
show('strlen()', fn() => strlen());
show('count()', fn() => count());
show('is_null(1, 2)', fn() => is_null(1, 2));
show('strlen(...[])', fn() => strlen(...['abc']));
show('strlen(string:)', fn() => strlen(string: 'abcd'));
