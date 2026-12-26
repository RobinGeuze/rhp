<?php
// Writes to a DateInterval that meet an error handler that throws, magic
// methods, and typed properties without a value.
class D2 extends DateInterval { public readonly int $ro; public int $u; }
class E2 extends DateTime { public int $u; }
var_dump(new D2('P1D'), new E2('2020-01-01 UTC'));

$i = new DateInterval('P1D');
@$i->zz = 1;
$r = &$i->zz;
$r = 5;
var_dump($i);

class DM extends DateInterval {
    function __get($n) { echo "get $n\n"; return 5; }
    function __isset($n) { echo "isset $n\n"; return true; }
    function __unset($n) { echo "unset $n\n"; }
    function __set($n, $v) { echo "set $n\n"; }
}
$i = new DM('P1D');
var_dump(isset($i->d->x), isset($i->d[0]), $i->nope ?? 'def', isset($i->days), isset($i->nope), empty($i->nope));
class N extends DateInterval { function __isset($n) { echo "isset $n\n"; return true; } }
$i = new N('P1D');
var_dump(isset($i->nope), isset($i->days));

// The value converted with a warning is stored although the handler threw.
set_error_handler(function ($n, $m) { throw new Exception($m); });
$z = new DateInterval('P7D');
foreach ([new stdClass, 1e30] as $v) {
    try { $z->d = $v; } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    var_dump($z->d);
}
