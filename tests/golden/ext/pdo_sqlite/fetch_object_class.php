<?php
// The class argument of PDOStatement::fetchObject() is zpp's `C`.
class C { public $a; function __construct(...$x) {} }
class N { public $a; }
$db = new PDO('sqlite::memory:');
$str = new class { function __toString(): string { return 'C'; } };
spl_autoload_register(function ($c) { echo "load $c\n"; });
foreach ([[], [null], [1], [1.5], [true], [''], ['Nope'], ["C\0x"], ['\C'], ['c'], [[]], [new stdClass], [$str], ['N', []], ['N', [1]], [null, [1]], ['C', [1, 2]]] as $args) {
    try {
        echo get_class($db->query('select 1 a')->fetchObject(...$args)), "\n";
    } catch (Throwable $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
}
echo new ReflectionMethod('PDOStatement', 'fetchObject');
