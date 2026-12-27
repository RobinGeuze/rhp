<?php
// A subclass may use the names of the prelude's own members, and nothing
// that asks for them finds them.
class Z { function m() {} static function s() { return static::class; } }
class Y extends Z { function m() {} }
class W1 extends ReflectionMethod { private $__r = 'x'; private function __proto() { return 'x'; } }
class W2 extends ReflectionMethod { public $__r = 'mine'; protected function __proto() { return 1; } }
$w = new W1('Y', 'm');
echo $w->getPrototype()->class, "\n", get_class($w), "\n";
$w = new W2('Y', 's');
var_dump($w->__r);
$w->__r = 'nope';
var_dump($w->invoke(null), $w->hasPrototype(), (string) $w === (string) new ReflectionMethod('Y', 's'), (new W2('Y', 'm'))->getPrototype()->class);
foreach (['ReflectionMethod' => ['__r', '__i', '__l'], 'ReflectionClass' => ['__c', '__o'], 'ReflectionProperty' => ['__i', '__c'], 'W1' => ['__r', '__i'], 'W2' => ['__r', '__l']] as $c => $names) {
    foreach ($names as $n) {
        echo $c, ' ', $n, ' ', var_export(property_exists($c, $n), true), ' ', var_export((new ReflectionClass($c))->hasProperty($n), true), "\n";
    }
}
var_dump(property_exists($w, '__i'), property_exists($w, 'name'));

// `self::class` is no constant.
class R { const K = 1; function f($x = self::class, $y = self::K, $z = R::class) {} }
trait T { function f($x = self::class, $y = [self::class]) {} }
foreach (['R', 'T'] as $c) {
    foreach ((new ReflectionMethod($c, 'f'))->getParameters() as $p) {
        echo $p, ' ';
        var_dump($p->isDefaultValueConstant(), $p->getDefaultValueConstantName());
    }
}

// What Reflection keeps of a class does not count as the script's memory.
$doc = '/** ' . str_repeat('text ', 300) . '*/';
for ($i = 0; $i < 80; $i++) {
    eval("class U$i { " . implode('', array_map(fn($k) => "$doc function m$k(array \$a, ?int \$b = null, string ...\$c): ?string { return null; }\n", range(1, 9))) . '}');
}
$count = function () { for ($i = 0, $n = 0; $i < 80; $i++) { foreach ((new ReflectionClass("U$i"))->getMethods() as $m) { $n += strlen($m->getDocComment()) + count($m->getParameters()); } } return $n; };
$before = memory_get_usage();
var_dump($count(), $count());
$grown = memory_get_usage() - $before;
var_dump(abs($grown) < 100000);
