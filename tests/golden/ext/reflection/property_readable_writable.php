<?php
// ReflectionProperty::isReadable() and isWritable().
class A {
    public int $pub = 1;
    protected int $prot = 2;
    private int $priv = 3;
    public private(set) int $privSet = 4;
    public protected(set) int $protSet = 5;
    public readonly int $ro;
    public int $uninit;
    public int $getOnly { get => 1; }
    public int $setOnly { set { } }
    public int $backed = 1 { get => $this->backed; }
    public static int $st = 1;
    public static int $stUninit;
    private static int $stPriv = 1;
}
class B extends A { public function __construct() { $this->ro = 1; } public int $getOnly { get => 2; set { } } }
class C {}
$b = new B;
foreach ((new ReflectionClass('A'))->getProperties() as $p) {
    echo str_pad($p->name, 10);
    foreach ([null, 'A', 'B', 'C'] as $scope) {
        foreach ($p->isStatic() ? [null] : [null, $b] as $o) {
            echo ' ', (int) $p->isReadable($scope, $o), (int) $p->isWritable($scope, $o);
        }
    }
    echo "\n";
}
// Asymmetric visibility of static properties.
class AS_ { public private(set) static int $a = 1; public protected(set) static int $b = 1; protected private(set) static int $c = 1; public static int $d = 1; }
foreach ((new ReflectionClass('AS_'))->getProperties() as $p) {
    echo $p->getModifiers(), ' ', $p;
    var_dump($p->isWritable(null), $p->isWritable('AS_'));
}
// Magic accessors, unset() slots, dynamic properties.
class M {
    public int $a = 1;
    public $b;
    private $c;
    public function __get($n) { return 1; }
    public function __isset($n) { echo "isset($n) "; return $n !== 'b'; }
}
class MS extends M { public function __set($n, $v) {} }
$m = new MS; unset($m->a, $m->b); $m->dyn = 1;
foreach (['a', 'b', 'c'] as $n) {
    $p = new ReflectionProperty('M', $n);
    var_dump($p->isReadable(null, $m), $p->isReadable(null), $p->isWritable(null, $m), $p->isWritable(null, new M));
}
$d = new C; @$d->dyn = 1;
$p = new ReflectionProperty($d, 'dyn');
var_dump($p->isReadable(null, $d), $p->isReadable(null, new C), $p->isWritable(null, $d), $p->isWritable('Missing', $d));
// Enum cases.
enum E: int { case X = 1; }
foreach (['name', 'value'] as $n) {
    $p = new ReflectionProperty('E', $n);
    var_dump($p->isReadable(null, E::X), $p->isWritable(null, E::X), $p->isWritable('E', E::X));
}
// Lazy objects are initialized only when the slot's state matters.
$r = new ReflectionClass('B');
$l = $r->newLazyGhost(function ($o) { echo "init "; });
var_dump((new ReflectionProperty('A', 'getOnly'))->isReadable(null, $l), $r->isUninitializedLazyObject($l));
var_dump((new ReflectionProperty('A', 'pub'))->isWritable(null, $l), $r->isUninitializedLazyObject($l));
var_dump((new ReflectionProperty('A', 'pub'))->isReadable(null, $l), $r->isUninitializedLazyObject($l));
$x = $r->newLazyProxy(function ($o) { echo "init "; return new B; });
var_dump((new ReflectionProperty('A', 'ro'))->isWritable('A', $x), $r->isUninitializedLazyObject($x));
// Errors.
foreach ([['A', 'st', null, $b], ['A', 'pub', null, new C], ['A', 'pub', 'Missing', null], ['A', 'prot', "Mis\0sing", $b]] as [$c, $n, $scope, $o]) {
    foreach (['isReadable', 'isWritable'] as $f) {
        try { var_dump((new ReflectionProperty($c, $n))->$f($scope, $o)); }
        catch (Throwable $e) { echo get_class($e), ': ', str_replace("\0", '\0', $e->getMessage()), "\n"; }
    }
}
