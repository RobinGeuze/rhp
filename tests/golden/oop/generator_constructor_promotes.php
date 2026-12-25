<?php
// A constructor that is a generator sets its promoted properties when it is called.
class G { function __construct(public $a, protected int $b = 5, public readonly string $c = 'x', public private(set) array $d = []) { yield 1; echo "ran $a\n"; } }
$g = new G(1); var_dump($g);
try { $g = new G(1, 'zz'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
$g = new G(new G(2), '7', 'c', [1]); print_r($g);
class H extends G { function __construct($z) { foreach (parent::__construct($z) as $v) echo "v$v\n"; } } var_dump(new H(3));
class K { function __construct(public $a, public string $q { set => $value . '!'; }) { yield 1; } } var_dump(new K(new stdClass, "x"));
class R { function __construct(public &$r) { $r++; yield 1; } } $x = 1; $o = new R($x); $x = 7; var_dump($o);
abstract class P { public function __construct(public int $n) { yield; } } class Q extends P {} var_dump(new Q('12'));
class G1 { function __construct(public $a, protected int $b = 5) { yield 1; } }
class H1 extends G1 { function __construct() { parent::__construct(3); } } var_dump(new H1);
var_dump((new ReflectionClass('G1'))->newInstance(4), (new ReflectionClass('G1'))->newInstanceArgs(['b' => 1, 'a' => 2]));
$o = (new ReflectionClass('G1'))->newInstanceWithoutConstructor(); var_dump($o); $o->__construct(1, 2); var_dump($o);
$l = (new ReflectionClass('G1'))->newLazyGhost(function ($o) { $o->__construct(8); }); echo $l->a, "\n";
call_user_func([$o, '__construct'], 11); echo $o->a, "\n"; (new ReflectionMethod('G1', '__construct'))->invoke($o, 12); echo $o->a, "\n";
$c = $o->__construct(...); $c(13); echo $o->a, "\n"; $o->__construct(b: 2, a: 14); echo $o->a, "\n"; $o->__construct(...[15]); echo $o->a, "\n";
class T { function __construct(public $a { set { echo "hook "; throw new Exception('h'); } }) { yield 1; } } try { new T(1); } catch (Exception $e) { echo $e->getMessage(), ' ', $e->getLine(), "\n", $e->getTraceAsString(), "\n"; }
class U { function __construct(public $a = new Foo) { yield 1; } } try { new U; } catch (Error $e) { echo $e->getMessage(), "\n"; }
class M { function __construct(public $a = __LINE__, $n = undefined_const) { yield 1; } } try { $m = new M(3, 4); echo $m->a; new M; } catch (Error $e) { echo $e->getMessage(), "\n"; }
