<?php
// Calls with destructible objects among their arguments leave no memory behind.
class Q { function need($x) {} function __destruct() {} }
class R { function need($x) {} }
function big($a) {}

$calls = [
    'array_map' => function () { array_map(fn($x) => 1, [new Q]); },
    'array_map, plain' => function () { array_map(fn($x) => 1, [new R]); },
    'usort' => function () { $a = [new Q, new Q, new Q]; usort($a, fn($a, $b) => 1); },
    'array_filter' => function () { array_filter([new Q], fn($a) => 1); },
    'too few arguments' => function () { try { (new Q)->need(); } catch (Error $e) {} },
    'array_walk' => function () { $a = [new Q]; array_walk($a, fn($a) => 1); },
    'more arguments' => function () { big(1, new Q, 2, 3); },
    'shared' => function () { $q = []; for ($i = 0; $i < 40; $i++) { $q[] = [new Q, $i]; } $r = $q; $r[] = 1; },
];
foreach ($calls as $name => $call) {
    for ($i = 0; $i < 500; $i++) {
        $call();
    }
    $before = memory_get_usage();
    for ($i = 0; $i < 3000; $i++) {
        $call();
    }
    echo $name, ': ', memory_get_usage() - $before < 3000 ? "none left\n" : "grows\n";
}
