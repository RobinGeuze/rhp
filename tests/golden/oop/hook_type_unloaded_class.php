<?php
// A hooked property whose type names a class that is not loaded.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
abstract class A { abstract public Foo $p { set; } } interface I { public Foo|Bar $p {get; set;} } class C { public Baz|Foo $x { set => $value; } } echo "ok
";
