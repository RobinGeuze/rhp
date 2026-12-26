<?php
// C: data that names __PHP_Incomplete_Class itself, and R: to the array being read.
set_error_handler(function ($n, $m) {
    echo "[$n] $m\n";
    return true;
});
class W { public int $x = 1; public $y; public ?W $w = null; public ?array $a = null; public iterable $i = []; }
foreach ([
    'C:22:"__PHP_Incomplete_Class":2:{ab}',
    'a:2:{i:0;C:22:"__php_incomplete_class":0:{}i:1;i:5;}',
    'C:7:"Unknown":2:{ab}',
    'C:1:"W":2:{ab}',
    'a:1:{i:0;O:1:"W":1:{s:1:"x";R:1;}}',
    'a:1:{i:0;O:1:"W":1:{s:1:"w";R:1;}}',
    'a:1:{i:0;O:1:"W":1:{s:1:"y";R:1;}}',
    'a:1:{i:0;O:1:"W":1:{s:1:"a";R:1;}}',
    'a:1:{i:0;O:1:"W":1:{s:1:"i";R:1;}}',
    'a:2:{i:0;R:1;i:1;i:2;}',
    'a:1:{i:0;r:1;}',
    'a:1:{i:0;a:2:{i:0;R:2;i:1;R:1;}}',
] as $s) {
    echo $s, "\n";
    try {
        $v = unserialize($s);
        var_dump($v);
        echo is_array($v) ? count($v) : '-', "\n";
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
    unset($v, $e);
}
