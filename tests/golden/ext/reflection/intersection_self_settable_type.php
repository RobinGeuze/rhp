<?php
// `self` in intersection types, getSettableType() of hooked properties,
// ReflectionConstant's names and file, createFromMethodName().
interface I {} interface J {}
class P {} class A extends P implements I {
  function f(self&I $a, (parent&I)|null $b, (self&J)|(I&J)|int $c): static { return $this; }
  public int $h { get => 1; set(int|string $v) {} }
  public int $g { get => 1; }
  public int $b { get => $this->b; }
  public int $s = 1 { set => $value + 1; }
  public $u { get => 1; set {} }
  public string $n = 'x'; public $d;
}
abstract class AB { abstract public int $a { get; } }
foreach ((new ReflectionMethod('A', 'f'))->getParameters() as $p) { echo $p->getType(), ' ', get_class($p->getType()), ' ', $p, "\n"; }
foreach (['h', 'g', 'b', 's', 'u', 'n', 'd'] as $n) { $p = new ReflectionProperty('A', $n); echo $n, ' '; var_dump((string) $p->getType(), (string) $p->getSettableType()); }
var_dump((string) (new ReflectionProperty('AB', 'a'))->getSettableType());
foreach (['ReflectionClass', 'ReflectionObject', 'ReflectionProperty', 'ReflectionMethod', 'ReflectionParameter', 'ReflectionClassConstant', 'ReflectionEnum'] as $c) {
  try { $c === 'ReflectionParameter' ? new $c(['Zork', 'x'], 0) : ($c === 'ReflectionClass' || $c === 'ReflectionEnum' ? new $c('Zork') : new $c('Zork', 'x')); } catch (Throwable $e) { echo $c, ' ', get_class($e), ' ', $e->getCode(), ' ', $e->getMessage(), "\n"; }
}
define('N\c', 1); const LOW = 2;
foreach (['A::X', 'K::S', '\PHP_OS_FAMILY', '\\\\LOW', '\n\c', 'n\c', 'LOW', 'low', 'true', 'nUlL', 'INF', '', 'PHP_INT_MAX'] as $n) {
  try { $c = new ReflectionConstant($n); var_dump($c->name, $c->getName(), $c->inNamespace(), $c->getNamespaceName(), $c->getShortName()); echo $n === 'PHP_INT_MAX' || $n === '\PHP_OS_FAMILY' ? '' : $c; } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; }
}
abstract class M extends ReflectionMethod {} class M2 extends ReflectionMethod { public $z = 3; function __construct() { echo "no"; } }
foreach ([1 => fn() => M::createFromMethodName('ArrayObject::count'), fn() => M2::createFromMethodName('ArrayObject::count'), fn() => ReflectionMethod::createFromMethodName('x'), fn() => ReflectionMethod::createFromMethodName('x::y'), fn() => ReflectionMethod::createFromMethodName('A::y'), fn() => @new ReflectionMethod(new A), fn() => @new ReflectionMethod('x'), fn() => new ReflectionMethod('A::f', null)] as $f) {
  try { $m = $f(); echo get_class($m), ' ', $m->class, ' ', $m->name, ' ', $m->z ?? '', "\n"; } catch (Throwable $e) { echo get_class($e), ' ', $e->getCode(), ' ', $e->getMessage(), "\n"; }
}
class PR { function __construct(public $a, public int $b, protected $c = 5) {} } echo new ReflectionProperty('PR', 'a');
eval('const EV = 1;'); foreach (['LOW', 'N\c', 'EV', 'E_ALL'] as $n) { $f = (new ReflectionConstant($n))->getFileName(); echo $f ? basename($f) : 'false', "\n"; }
