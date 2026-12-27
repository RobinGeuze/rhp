<?php
// Long chains held by the native state of objects are freed without the stack.
$w = new WeakMap;
$p = null;
for ($i = 0; $i < 20000; $i++) {
    $o = new stdClass;
    $w[$o] = $p;
    $p = $o;
}
unset($o);
$p = null;
echo count($w), "\n";
$a = null;
for ($i = 0; $i < 25000; $i++) {
    $q = new SplFixedArray(1);
    $q[0] = $a;
    $a = $q;
}
unset($q);
$a = null;
class B { public $c; function __unserialize(array $d): void { $this->c = $d[0]; } }
$n = 4000;
$v = unserialize(str_repeat('O:1:"B":1:{i:0;', $n) . 'i:1;' . str_repeat('}', $n));
echo gettype($v), "\n";
$s = simplexml_load_string(str_repeat('<a>', 1000) . str_repeat('</a>', 1000), 'SimpleXMLElement', LIBXML_PARSEHUGE);
echo strlen(print_r($s, true)), "\n";
// The PHP functions that print_r() calls down there check the limit of the stack they run on.
class N { public $n; function __debugInfo(): array { return ['n' => $this->n]; } }
$p = null;
for ($i = 0; $i < 1500; $i++) {
    $o = new N;
    $o->n = $p;
    $p = $o;
}
echo md5(print_r($p, true)), "\n";
// var_dump() keeps to the stack limit, which php reaches much later than these.
function dumped($v) {
    ob_start();
    var_dump($v);
    return md5(preg_replace('/#\d+/', '#', ob_get_clean()));
}
echo dumped($p), "\n";
$p = null;
for ($i = 0; $i < 400; $i++) {
    $o = new SplObjectStorage;
    $o[$p ?? new stdClass] = $i;
    $p = $o;
}
echo dumped($p), "\n";
