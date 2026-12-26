<?php
// A destructor that throws as `new` lets go of its arguments, or as its
// constructor returns, fails the `new`: the object is never destructed.
class T { public function __destruct() { echo '~T '; throw new Exception('from T'); } }
class C0 { public function __destruct() { echo '~C '; } }
class C1 { public function __construct() { $t = new T; echo "body "; } public function __destruct() { echo '~C1 '; } }
class C2 { public $a; public function __construct($a=null) { echo "body "; } public function __destruct() { echo '~C2 '; } }
class C3 { public function __construct($a=null) { global $g; $g = $this; $t = new T; echo "body "; } public function __destruct() { echo '~C3 '; } }
$tests = [fn() => new C0(new T), fn() => new C1, fn() => new C1(1, print('x ')), fn()=>new C2(new T), fn() => new C2(new T, print('y ')), fn() => new C3, fn()=>new C2(...[new T]), fn()=>new C0(...[new T]), fn()=>new C0(new T, print('z ')),
 function() { foreach (['C2','Nope'] as $c) { $x = new $c; $x = null; echo '; '; } },
 function() { foreach (['C2','Nope'] as $c) { $x[] = new $c(print('k ')); echo '; '; } },
 function() { $l=[]; $i=0; while ($l[] = new (['C2','Nope'][$i++])); },
];
foreach ($tests as $k => $t) { try { $r = $t(); $r = null; } catch (Throwable $e) { echo '[', $e->getMessage(), '] '; $e = null; } $g = null; echo "$k\n"; }
