<?php
// Ordinary objects coming and going while objects with a destructor are
// alive (Psalm and PHPUnit keep Amp streams, channels and temp files open).
final class Handle { public static int $closed = 0; public function __destruct() { self::$closed++; } }
final class Node { public function __construct(public int $v, public ?Node $next = null) {} }
$open = [];
for ($i = 0; $i < 200; $i++) { $open[] = new Handle(); }
$t = 0;
for ($i = 0; $i < 350000; $i++) {
    $n = new Node($i, new Node($i + 1));
    $t += $n->v + $n->next->v;
    $n = null;
    if ($i % 1000 === 0) { array_pop($open); $open[] = new Handle(); }
}
$open = [];
echo $t, ' ', Handle::$closed, "\n";
