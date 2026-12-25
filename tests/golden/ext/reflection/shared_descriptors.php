<?php
// Reflection objects of one class share what describes it; none may see
// what another one, or a change to the class's state, did.
interface I { public function m(int $a = 1): ?string; }
abstract class P implements I {
    private function hidden() {}
    protected static function make(self|null $x, string ...$r): static { return new static; }
    public function __construct(protected int $id = self::N, public readonly ?I $i = null) {}
    const N = 4;
}
final class C extends P {
    public static $count = 0;
    public $pending = self::N * 2;
    private ?array $list = [1];
    public function m(int $a = 1, &$b = null): ?string { return null; }
    /** doc */
    final protected function Mixed(): void {}
}
enum E: string { case A = 'a'; public function f() {} }

$names = fn($l) => implode(' ', array_map(fn($m) => $m->class . '::' . $m->name, $l));
$r = new ReflectionClass('c');
for ($i = 0; $i < 2; $i++) {
    echo $names($r->getMethods()), "\n";
    echo $names($r->getMethods(ReflectionMethod::IS_STATIC | ReflectionMethod::IS_FINAL)), "\n";
    echo $names($r->getMethods(0)), "|\n";
    echo $names((new ReflectionClass('E'))->getMethods()), "\n";
    echo $names($r->getProperties()), "\n";
    echo $names($r->getProperties(ReflectionProperty::IS_PRIVATE)), "\n";
}
$a = $r->getMethod('MIXED');
$b = new ReflectionMethod('C', 'mixed');
var_dump($a == $b, $a === $b);
print_r($a);
var_dump($r->getMethods()[0] !== $r->getMethods()[0]);
var_dump($r->hasMethod('M'), $r->hasMethod('hidden'), $r->hasMethod('nope'), $r->hasProperty('list'), $r->hasProperty('List'));
echo $r->getConstructor()->class, ' ', $r->getConstructor()->getNumberOfRequiredParameters(), "\n";
var_dump((new ReflectionClass('I'))->getConstructor());
try { $r->getMethod('nope'); } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; }
try { $r->getProperty('nope'); } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; }

foreach ($r->getConstructor()->getParameters() as $p) {
    echo $p, ' ', $p->getDeclaringFunction()->name, ' ', $p->getDeclaringClass()->name, ' ', json_encode($p->getDefaultValue()), "\n";
}
print_r($r->getMethod('m')->getParameters());

// A static's value, a default that is evaluated later, a subclass's objects.
$show = fn() => print(json_encode([$r->getStaticPropertyValue('count'), $r->getProperty('count')->getDefaultValue(), $r->getProperty('pending')->getDefaultValue(), $r->getDefaultProperties()['pending']]) . "\n");
$show();
C::$count = 7;
new C;
$show();
class RC extends ReflectionClass { public function getMethod(string $n): ReflectionMethod { return parent::getMethod('m'); } }
echo get_class((new RC('C'))->getMethod('x')), ' ', (new RC('C'))->getMethod('x')->name, "\n";
$o = new C;
$o2 = new ReflectionObject($o);
echo count($o2->getMethods()), ' ', $o2->getMethod('m')->invoke($o) ?? 'null', "\n";
echo $names((new ReflectionObject((object) ['x' => 1, 'y' => 2]))->getProperties()), "\n";
class_alias('C', 'Alias');
echo (new ReflectionMethod('Alias', 'm'))->class, ' ', (new ReflectionClass('Alias'))->getMethod('m')->class, "\n";

// The closure's __invoke is not a method of the class's table.
$f = function (int $q) {};
echo $names((new ReflectionClass($f))->getMethods()), "\n";
echo count((new ReflectionObject($f))->getMethod('__invoke')->getParameters()), "\n";

// What depends on the class a method was looked up in.
interface J { public static function make(self|null $x, string ...$r): static; public function getId(); }
class Q { public function getId() { return static::class; } public static function who() { return static::class; } }
class D extends Q implements J { public static function make(J|null $x, string ...$r): static { return new self; } }
class DD extends D {}
foreach (['Q', 'D', 'DD'] as $c) {
    foreach ((new ReflectionClass($c))->getMethods() as $m) {
        echo $c, ' ', $m->class, '::', $m->name, ' ', $m->hasPrototype() ? $m->getPrototype()->class : '-', ' ', strtok((string) $m, '{'), "\n";
    }
    try { (new ReflectionMethod($c, 'who'))->getPrototype(); } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; }
    echo (new ReflectionMethod($c, 'who'))->invoke(null), ' ', (new ReflectionClass($c))->getMethod('who')->invoke(null), "\n";
}
