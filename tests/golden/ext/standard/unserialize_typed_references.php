<?php
// A typed property that unserialize() makes a reference keeps its type.
class T { public int $a = 1; public $r; }
class U { public $r; public int $a = 1; }
function assign(mixed &$slot): void
{
    try {
        $slot = 'text';
    } catch (TypeError $e) {
        echo $e->getMessage(), "\n";
    }
}
$x = unserialize('a:2:{i:0;O:1:"T":1:{s:1:"a";i:5;}i:1;R:3;}');
assign($x[1]);
var_dump($x);
foreach ([new T, new U] as $o) {
    $o->r = &$o->a;
    $y = unserialize(serialize($o));
    assign($y->r);
    var_dump($y);
}
$z = unserialize('O:1:"T":2:{s:1:"a";i:5;s:1:"r";i:6;}');
assign($z->r);
var_dump($z->r);
