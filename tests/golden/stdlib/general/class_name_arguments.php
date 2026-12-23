<?php
// Arguments that name a class: strings and Stringable objects only.
ob_start(fn($out) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $out));
class Str { function __construct(private $s) {} function __toString(): string { return $this->s; } }
class A { public $p = 1; }
class B extends A {}
$t = function ($f) { try { var_dump($f()); } catch (Throwable $e) { echo $e::class, ': ', $e->getMessage(), "\n"; } };
foreach (['A', new Str('A'), new Str('Nope'), 'Nope', '', "A\0b", 1, 1.5, true, null, [], new B, fn() => 1] as $v) {
    $t(fn() => get_class_vars($v));
    $t(fn() => get_parent_class($v));
    $t(fn() => count(get_class_methods($v)));
}
$t(fn() => simplexml_load_string('<a/>', 'A'));
$t(fn() => simplexml_load_string('<a/>', 'Nope'));
$t(fn() => simplexml_load_string('<a/>', 3));
$t(fn() => simplexml_load_string('<a/>', null));
$t(fn() => is_a('B', 'A'));
$t(fn() => is_a('B', 'A', true));
$t(fn() => is_a('Nope', 'A'));
$t(fn() => is_a(new B, 'A'));
$t(fn() => is_a(1, 'A'));
$t(fn() => is_subclass_of('B', 'A'));
$t(fn() => is_subclass_of('B', 'A', false));
$t(fn() => is_subclass_of(new B, 'A', false));
$m = get_class_methods('closure');
sort($m);
echo implode(' ', $m), "\n";
$t(fn() => array_merge([1], a: [2]));
$t(fn() => max(1, 2, b: 3));
$t(fn() => sprintf('%s', x: 3));
