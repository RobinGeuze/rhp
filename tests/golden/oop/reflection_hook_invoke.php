<?php
// ReflectionMethod of a property hook: invoke() and getClosure().
class P { public $h { get => static::class; set($v) { echo "set $v\n"; } } protected $q { get => 'q'; } }
class B extends P { public $w = 3 { get { return $this->w * 2; } set => $value + 1; } }
$r = new ReflectionClass('B');
$b = new B;
foreach (['h', 'w'] as $p) {
    $q = $r->getProperty($p);
    $g = $q->getHook(PropertyHookType::Get);
    $s = $q->getHook(PropertyHookType::Set);
    var_dump($g->invoke($b), $s->invoke($b, 5), $g->invokeArgs($b, []));
    $c = $g->getClosure($b);
    var_dump($c(), $s->getClosure($b)(8), $b);
    var_dump(call_user_func($c), array_map($s->getClosure($b), [9]), $c);
    echo $g->name, ' ', $g->class, "\n";
    foreach ([fn() => $g->invoke(new stdClass), fn() => $g->invoke(null), fn() => $s->invoke($b), fn() => $c(1, 2), fn() => [$b, "\$$p::get"](), fn() => $b->{"\$$p::get"}(), fn() => $s->invoke($b, value: 4)] as $f) {
        try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
    }
}
var_dump($r->getProperty('q')->getHook(PropertyHookType::Get)->invoke($b));
