<?php
// Reflection as containers, test runners and serializers use it: a class's
// methods, constructor, parameters and their types, again and again.
interface Shape { public function area(float $scale = 1.0): float; }
abstract class Base implements Shape {
    public function __construct(protected string $name, private ?Shape $inner = null, int|float ...$rest) {}
    /** Doc. */
    public function getName(): string { return $this->name; }
    protected static function make(array $options = ['a' => 1], self|null $x = null): static { return new static('x'); }
}
final class Square extends Base {
    private $side = 1;
    public function area(float $scale = 1.0): float { return $this->side * $scale; }
    public function setSide(int $side): void { $this->side = $side; }
    private function hidden() {}
}
$n = 0;
for ($i = 0; $i < 3000; $i++) {
    foreach (['Square', 'ArrayObject'] as $class) {
        $r = new ReflectionClass($class);
        foreach ($r->getMethods() as $m) {
            $n += strlen($m->getName()) + $m->getNumberOfParameters() + ($m->isStatic() ? 1 : 0);
        }
        foreach ($r->getConstructor()->getParameters() as $p) {
            $n += $p->getPosition() + strlen((string) $p->getType()) + ($p->isDefaultValueAvailable() ? 1 : 0);
        }
        $n += count($r->getMethods(ReflectionMethod::IS_PUBLIC));
    }
    $n += $r->hasMethod('append') ? 1 : 0;
    $n += count((new ReflectionMethod('Square', 'setSide'))->getParameters());
    $n += $r->getMethod('append')->isPublic() ? 1 : 0;
    $n += count((new ReflectionClass('Square'))->getProperties());
}
echo $n, "\n";
