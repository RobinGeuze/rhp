<?php
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class B { public $x = 1; public $y; const C = 1; function __construct(public $pr, protected int $q = 1, public $w = 5) {} function m($a) {} public $v { get => 1; } }
enum E { case A; }
class RP extends ReflectionProperty { public $mine = 1; public $__c = 'c'; private $__i = 'i'; function set() { $this->name = 'q'; } }
class RC extends ReflectionClass { public string $class = 'k'; }
class RN extends ReflectionNamedType { public $name; }
$os = [new ReflectionProperty('B', 'x'), new RP('B', 'x'), new RC('B'), new ReflectionClass('B'), new ReflectionObject(new B(1)), new ReflectionMethod('B', 'm'), new ReflectionParameter(['B', 'm'], 0),
  new ReflectionFunction('strlen'), new ReflectionClassConstant('B', 'C'), new ReflectionEnumUnitCase('E', 'A'), new ReflectionExtension('json'), new ReflectionConstant('E_ALL'), (new ReflectionFunction('strlen'))->getReturnType()];
foreach ($os as $o) {
    echo get_class($o), "\n";
    foreach (['name', 'class', 'other'] as $p) {
        foreach (['set' => function () use ($o, $p) { $o->$p = 'z'; }, 'cat' => function () use ($o, $p) { $o->$p .= 'z'; }, 'ref' => function () use ($o, $p) { $r = &$o->$p; $r = 'r'; }, 'refl' => function () use ($o, $p) { (new ReflectionProperty($o, $p))->setValue($o, 's'); }, 'unset' => function () use ($o, $p) { unset($o->$p); }, 'again' => function () use ($o, $p) { $o->$p = 'z'; }] as $k => $f) {
            try { @$f(); echo " $p $k ", json_encode($o->$p ?? null), "\n"; } catch (Throwable $e) { echo " $p $k ", get_class($e), ': ', $e->getMessage(), "\n"; }
        }
    }
}
try { (new RP('B', 'x'))->set(); } catch (Throwable $e) { echo $e->getMessage(), "\n"; }
var_dump(property_exists('ReflectionMethod', '__i'), property_exists('ReflectionMethod', 'name'), property_exists('RP', '__c'), property_exists('RP', '__i'), property_exists('RP', 'mine'));
foreach ((new ReflectionClass('B'))->getProperties() as $p) { echo $p; var_dump($p->hasDefaultValue(), $p->getDefaultValue()); }
var_dump((new ReflectionClass('B'))->getDefaultProperties());
