<?php
// Every kind of value written to every kind of typed property.
set_error_handler(function ($no, $msg) { echo "[$msg]\n"; return true; });
interface I {} class A implements I {} class B extends A {} enum E { case X; }
class S { function __toString() { return 'str'; } }
class T {
    public $x; public $un;
    public int $i; public float $f; public string $s; public bool $b; public array $ar; public ?int $ni; public ?string $ns;
    public int|string $u; public int|false $if; public null|A $na; public A $a; public I $if2; public self $self; public object $ob; public iterable $it;
    public mixed $m; public (I&Stringable)|int $dnf; public true $tr; public E $e; public Closure $c; public static ?self $inst;
}
$vals = ['int' => 5, 'float' => 1.5, 'whole' => 2.0, 'num' => '12', 'str' => 'abc', 'true' => true, 'false' => false, 'null' => null,
    'arr' => [1], 'A' => new A, 'B' => new B, 'S' => new S, 'E' => E::X, 'fn' => fn() => 1, 'T' => new T];
foreach (array_keys(get_class_vars('T') + ['i' => 0, 'f' => 0, 's' => 0, 'b' => 0, 'ar' => 0, 'ni' => 0, 'ns' => 0, 'u' => 0, 'if' => 0, 'na' => 0, 'a' => 0,
    'if2' => 0, 'self' => 0, 'ob' => 0, 'it' => 0, 'm' => 0, 'dnf' => 0, 'tr' => 0, 'e' => 0, 'c' => 0]) as $p) {
    if ($p === 'inst' || $p === 'x' || $p === 'un') continue;
    foreach ($vals as $n => $v) {
        $o = new T;
        try {
            // the first write, then one over the value it left
            $w = eval(MODE . "return function (\$o, \$v) { \$o->x = \$o->$p = \$v; \$o->$p = \$v; };");
            $w($o, $v);
            echo "$p=$n ", get_debug_type($o->x), ' ', get_debug_type($o->$p), "\n";
            // over a value of another type
            $o->un = null; $o->$p = $vals[$n === 'null' ? 'int' : 'null'];
        } catch (Error $e) { echo "$p=$n ", $e->getMessage(), "\n"; }
    }
}
