<?php
// uninitialized(?self) prints the type as written.
ob_start(fn($b) => preg_replace('~\0[^"\n]*?:\d+\$[0-9a-f]+~', '', $b));
$o = new class { public ?self $a; public self|int $b; public ?stdClass $c; }; var_dump($o); print_r($o);
class Q { public ?self $a; public self|null|int $b; } var_dump(new Q);
echo new ReflectionProperty($o,'a'), new ReflectionProperty('Q','b');
try { $o->a = 5; } catch (TypeError $e) { echo $e->getMessage(); }
