<?php
declare(strict_types=1);
// The __invoke() of getMethod() and getMethods() is of no object, so it runs any closure.
$f = function ($x = 1) { return 1; };
$g = function () { return 2; };
foreach (['ReflectionObject', 'ReflectionClass'] as $c) {
    var_dump((new $c($f))->getMethod('__INVOKE')->invoke($g));
    foreach ((new $c($f))->getMethods() as $m) {
        if ($m->name === '__invoke') { var_dump($m->invoke($g), $m->invokeArgs($g, [])); }
    }
}
var_dump((new ReflectionClass('Closure'))->getMethod('__invoke')->invoke($g));
try { (new ReflectionMethod($f, '__invoke'))->invoke($g); } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; }

// setRawValue(): the property in effect for the object is static.
class A { static $s = 1; }
class B extends A {}
#[AllowDynamicProperties] class C {}
set_error_handler(fn($n, $m) => print("[$n] $m\n"));
foreach (['A', 'B'] as $c) {
    foreach (['A', 'B', 'C'] as $o) {
        echo "$c $o: ";
        $o = new $o;
        try { (new ReflectionProperty($c, 's'))->setRawValue($o, 1); print_r($o); } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; }
    }
}

// setValue() is an internal caller: a set hook's parameter coerces.
class H {
    public int $v { set => $value * 2; }
    public int $h { set { var_dump($value); $this->h = $value; } }
    public string $s { set(string|int $v) => strtoupper((string) $v); }
    public private(set) float $bk = 1.0 { set => $value; }
}
class I extends H {}
foreach (['H', 'I'] as $c) {
    $h = new $c;
    foreach ([['v', '7'], ['h', '7'], ['h', 1.0], ['h', true], ['s', 1.5], ['bk', '2'], ['bk', 3], ['h', 'x']] as [$p, $v]) {
        try { (new ReflectionProperty('H', $p))->setValue($h, $v); var_dump($h->$p); } catch (TypeError $e) { echo $p, ' ', $e->getMessage(), "\n"; }
    }
}
try { $h->h = '7'; } catch (TypeError $e) { echo strstr($e->getMessage(), ", called", true), "\n"; }
