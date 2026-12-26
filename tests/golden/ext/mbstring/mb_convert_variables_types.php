<?php
// mb_convert_variables() deprecates objects and warns about other types;
// what an object keeps outside its properties is left alone.
set_error_handler(function ($n, $m) {
    echo $n, ': ', $m, "\n";
    return true;
});
class X extends ArrayObject
{
    public $p = 'é';
}
$a = ['é', new ArrayObject([1]), 1, 1.5, null, [true]];
$o = new stdClass();
$o->x = 'é';
$o->f = fn() => 1;
var_dump(mb_convert_variables('latin1', 'UTF-8', $a, $o), bin2hex($a[0]), bin2hex($o->x));
$o = new X(['é', 1]);
var_dump(mb_convert_variables('latin1', ['UTF-8', 'SJIS'], $o), bin2hex($o[0]), bin2hex($o->p));
$o = new SplObjectStorage();
var_dump(mb_convert_variables('latin1', 'UTF-8', $o));
set_error_handler(function ($n, $m) {
    throw new Exception($m);
});
$a = ['é', 1, 'é'];
try {
    mb_convert_variables('latin1', 'UTF-8', $a);
} catch (Exception $e) {
    echo $e->getMessage(), "\n";
}
var_dump(bin2hex($a[0]), bin2hex($a[2]));
