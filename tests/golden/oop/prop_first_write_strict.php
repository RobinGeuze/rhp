<?php
declare(strict_types=1);
// The values a strict_types=1 file may write to typed properties for the
// first time: nothing is converted but int to float.
const MODE = 'declare(strict_types=1);';
require __DIR__ . '/prop_first_write.inc';

class N {
    public int $i; public float $f; public ?string $s;
    function __construct(public readonly float $r = 0.0) {}
    function i($v) { return $this->i = $v; }
    function f($v) { return $this->f = $v; }
    function s($v) { return $this->s = $v; }
}
$n = new N(3);
foreach ([1, 1.0, '1', true, null, new S] as $v) {
    foreach (['i', 'f', 's'] as $m) {
        try { var_dump($n->$m($v)); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
    }
}
var_dump($n);
