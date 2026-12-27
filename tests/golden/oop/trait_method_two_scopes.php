<?php
// A trait method's body is shared by the classes that use the trait, but
// what its calls find depends on the class it runs in.
trait T {
    private $n = 0;
    public function run(int $times) {
        $r = [];
        for ($i = 0; $i < $times; $i++) {
            $r[] = $this->hidden($i) . self::st() . static::st() . self::class . $this->typed($this);
        }
        return implode(' ', $r);
    }
    public function peek($o) { try { return $o->hidden('p'); } catch (Error $e) { return $e->getMessage(); } }
    protected static function st() { return '[' . self::class . '/' . static::class . ']'; }
    private function typed(self $x): self { return $x; }
    public function __toString(): string { return '.'; }
    public function counter() { static $c = 0; return ++$c; }
}
class A { use T; private function hidden($i) { return "A$i"; } }
class B { use T; private function hidden($i) { return "B$i"; } }
class A2 extends A { private function hidden($i) { return "A2-$i"; } protected static function st() { return '(A2)'; } }
class R { use T { run as protected prun; } private function hidden($i) { return "R$i"; } function go() { return $this->prun(2) . $this->run(1); } }
$a = new A; $b = new B; $a2 = new A2; $r = new R;
for ($k = 0; $k < 2; $k++) {
    foreach ([$a, $b, $a2, $b, $a] as $o) {
        echo $o->run(2), "\n";
    }
    echo $r->go(), "\n";
    foreach ([[$a, $a], [$a, $b], [$b, $b], [$b, $a], [$a, $a2], [$a2, $a2], [$a2, $b]] as [$x, $y]) {
        echo get_class($x), ' ', get_class($y), ': ', $x->peek($y), "\n";
    }
    echo $a->counter(), $b->counter(), $a2->counter(), $r->counter(), "\n";
}
try { (function () { return $this->typed(new B); })->call($a); } catch (TypeError $e) { echo preg_replace('/, called.*/', '', $e->getMessage()), "\n"; }
