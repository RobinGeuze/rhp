<?php
namespace Foo\Bar {
    ob_start(fn($out) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $out));
    const let = 5;
    const Is = 6;
}
namespace {
    const IS = 1;
    const let = 5;
    var_dump(define('let', 'x'), define('foo\\let', 'x'), define('Foo\\LET', 1), define('_', 1), define('a\\_', 1), define('islet', 1));
    var_dump(define('THIRD', 1, false), define('THIRDT', 1, true));
    class X {}
    var_dump(class_alias('X', 'let'), class_alias('X', 'a\\Is'), class_alias('X', '\\b\\_'), class_alias('X', 'IS'));
    set_error_handler(function ($n, $m) { throw new Exception($m); });
    try { define('ns\\is', 2); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    var_dump(\ns\is);
    try { define('THIRD2', 2, false); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    var_dump(defined('THIRD2'));
    try { class_alias('X', 'z\\let'); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    var_dump(class_exists('z\\let', false));
}
