<?php
// A compound assignment whose operator throws leaves the variable, element
// or property it was to change: null, as reading it for writing made it.
class X { function __toString(): string { throw new Exception("ts"); } }
class T { public $u; public ?array $n; public $v; public static $s; }
class G { private $d = ['x' => 1]; function __get($n) { echo "get $n\n"; return $this->d[$n] ?? null; } function __set($n, $v) { echo "set $n\n"; } }
function run(string $c): void {
    $a = ['z' => 1, 'r' => []]; $q = [1]; $r = &$q; $o = new stdClass; $t = new T; $g = new G; T::$s = null;
    unset($t->v);
    try { eval("$c;"); echo "no throw\n"; } catch (Throwable $e) { echo $c, ': ', $e->getMessage(), "\n"; }
    echo array_key_exists('l', get_defined_vars()) ? 'l=' . json_encode($l) . ' ' : '', json_encode([$a, $r, $o, (array) $t, T::$s]), "\n";
}
foreach (['$l', '$l["a"]["b"][]', '$a["k"]', '$a[]', '$a["new"]["q"]', '$a["r"]["q"]', '$r["k"]', '$o->p', '$o->p["k"]', '$t->n["k"]', '$t->v', '$g->x', '$g->no', 'T::$s["k"]', '$str["x"]'] as $v) {
    foreach (['+= []', '.= new X', '%= 0', '<<= -1'] as $op) { @run("$v $op"); }
}
