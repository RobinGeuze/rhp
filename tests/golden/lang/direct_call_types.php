<?php
// Every call runs several times from one site, with values that fit the
// declared type, that need a conversion and that are refused, in turn.
namespace App;

interface I {}
class A implements I { public function __toString(): string { return "A!"; } }
class B extends A {}
class C implements \Countable, \IteratorAggregate {
    public function count(): int { return 3; }
    public function getIterator(): \Iterator { return new \ArrayIterator([1]); }
}
enum Suit { case Hearts; }

function show(mixed $v): string {
    return match (true) {
        $v instanceof \Closure => 'Closure',
        is_object($v) => get_debug_type($v),
        default => json_encode($v, JSON_PRESERVE_ZERO_FRACTION) . ':' . get_debug_type($v),
    };
}

function any($x) { return $x; }
function int_(int $x) { return $x; }
function float_(float $x) { return $x; }
function string_(string $x) { return $x; }
function bool_(bool $x) { return $x; }
function true_(true $x) { return $x; }
function false_(false|int $x) { return $x; }
function null_(?int $x) { return $x; }
function implicit(?A $x = null) { return $x; }
function array_(array $x) { return $x; }
function iterable_(iterable $x) { return $x; }
function object_(object $x) { return $x; }
function callable_(callable $x) { return $x; }
function callarr(callable|array $x) { return $x; }
function union_(A|C|string|null $x) { return $x; }
function inter(\Countable&\Traversable $x) { return $x; }
function dnf((\Countable&\Traversable)|null|int $x) { return $x; }
function iface(I $x) { return $x; }
function clos(\Closure $x) { return $x; }
function enum_(Suit $x) { return $x; }

$values = [
    null, true, false, 0, 7, 1.5, 2.0, '', '5', '1.5x', 'strlen', 'abc', [], [1, 2],
    ['App\A', 'none'], new A, new B, new C, new \ArrayObject, fn() => 1, Suit::Hearts,
];
$funcs = [
    fn($v) => any($v), fn($v) => int_($v), fn($v) => float_($v), fn($v) => string_($v),
    fn($v) => bool_($v), fn($v) => true_($v), fn($v) => false_($v), fn($v) => null_($v),
    fn($v) => implicit($v), fn($v) => array_($v), fn($v) => iterable_($v),
    fn($v) => object_($v), fn($v) => callable_($v), fn($v) => callarr($v),
    fn($v) => union_($v), fn($v) => inter($v), fn($v) => dnf($v), fn($v) => iface($v),
    fn($v) => clos($v), fn($v) => enum_($v),
];
set_error_handler(function ($no, $msg) { echo "  [$msg]"; return true; });
foreach ($funcs as $n => $f) {
    echo "param $n:";
    foreach ([...$values, ...$values] as $v) {
        try {
            echo ' ', show($f($v));
        } catch (\TypeError $e) {
            echo ' -';
            if ($v === []) {
                echo preg_replace('/, called in .*/', '', $e->getMessage());
            }
        }
    }
    echo "\n";
}

class R {
    function int($v): int { return $v; }
    function float($v): float { return $v; }
    function string($v): string { return $v; }
    function nullable($v): ?A { return $v; }
    function self_($v): self { return $v; }
    function static_($v): static { return $v; }
    function call($v): callable { return $v; }
    function iter($v): iterable { return $v; }
    function truth($v): true|array { return $v; }
    function void_($v): void { if ($v) { return; } }
    function none($v): ?int { if ($v) { return 1; } }
    function never_($v): never { if ($v) { throw new \LogicException('thrown'); } }
    static function make($v): static { return $v ? new static : new self; }
}
class S extends R {}
$values[] = new R;
$values[] = new S;
foreach ([new R, new S, new R] as $o) {
    foreach (['int', 'float', 'string', 'nullable', 'self_', 'static_', 'call', 'iter', 'truth', 'void_', 'none', 'never_', 'make'] as $m) {
        $f = match ($m) {
            'int' => fn($v) => $o->int($v), 'float' => fn($v) => $o->float($v),
            'string' => fn($v) => $o->string($v), 'nullable' => fn($v) => $o->nullable($v),
            'self_' => fn($v) => $o->self_($v), 'static_' => fn($v) => $o->static_($v),
            'call' => fn($v) => $o->call($v), 'iter' => fn($v) => $o->iter($v),
            'truth' => fn($v) => $o->truth($v), 'void_' => fn($v) => $o->void_($v),
            'none' => fn($v) => $o->none($v), 'never_' => fn($v) => $o->never_($v),
            'make' => $o instanceof S ? fn($v) => S::make($v) : fn($v) => R::make($v),
        };
        echo get_class($o), "::$m:";
        foreach ($values as $v) {
            try {
                echo ' ', show($f($v));
            } catch (\TypeError $e) {
                echo ' -', $v === null ? $e->getMessage() : '';
            } catch (\LogicException $e) {
                echo ' ', $e->getMessage();
            }
        }
        echo "\n";
    }
}
