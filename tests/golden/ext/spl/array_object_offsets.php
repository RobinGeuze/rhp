<?php
// ArrayObject over a Closure and over objects with declared properties,
// numeric names in dumps, and writes by reference with offsetGet() given.
error_reporting(E_ALL & ~E_DEPRECATED);
$a = new ArrayObject(fn() => 1);
$a['x'] = 1;
var_dump($a['x'], count($a));

class B { public $a = 1; public $e = 0; public $n = null; }
foreach ([new B, (object) ['a' => 1, 'e' => 0, 'n' => null], ['a' => 1, 'e' => 0, 'n' => null]] as $s) {
    foreach (['a', 'e', 'n', 'zz'] as $k) {
        $o = new ArrayObject($s, ArrayObject::ARRAY_AS_PROPS);
        echo $k, json_encode([isset($o->$k), empty($o->$k), isset($o[$k]), empty($o[$k]), $o->offsetExists($k), property_exists($o, $k)]);
        $o->$k = 7;
        echo json_encode([isset($o->$k), empty($o->$k), isset($o[$k]), empty($o[$k])]), "\n";
    }
}

$o = new ArrayObject;
$o->__construct($o);
$o['5'] = 1;
$o['5x'] = 2;
print_r($o);

class G extends ArrayObject { function offsetGet($k): mixed { echo 'get '; return parent::offsetGet($k); } }
class D extends ArrayObject { function offsetGet($k = 7): mixed { echo 'get ', json_encode($k), ' '; return null; } }
class R extends ArrayObject { function &offsetGet($k = 7): mixed { echo 'get '; static $z = 1; return $z; } }
set_error_handler(function ($n, $m) { echo "[$m] "; });
$x = 5;
foreach (['G', 'D', 'R', 'ArrayObject'] as $c) {
    $o = new $c([], ArrayObject::ARRAY_AS_PROPS);
    foreach ([
        function () use ($o, &$x) { $o[] = &$x; },
        function () use ($o, &$x) { $o['p'] = &$x; },
        function () use ($o, &$x) { $o->zr = &$x; },
    ] as $f) {
        echo "$c: ";
        try { $f(); echo "ok\n"; } catch (Error $e) { echo get_class($e), ' ', $e->getMessage(), "\n"; }
    }
    var_dump(count($o));
}
