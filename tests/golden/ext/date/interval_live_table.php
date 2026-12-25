<?php
// A DateInterval's properties are written into its property table whenever
// php asks for that table: at each step of a loop over it.
error_reporting(E_ALL & ~E_DEPRECATED);
class DI extends DateInterval {}
function show($k, $v) { echo $k, '=', json_encode($v), ' '; }

foreach (['DateInterval', 'DI'] as $c) {
    echo "-- $c by value\n";
    $i = new $c('P1Y2M3D');
    foreach ($i as $k => $v) {
        show($k, $v);
        if ($k === 'y') { $i->m = 33; $i->dyn = 1; }
        if ($k === 'd') { $i->h = 44; $i->days = 3; unset($i->i); }
    }
    echo "\n-- nested\n";
    $i = new $c('P1D');
    foreach ($i as $k => $v) {
        echo $k, ' ';
        foreach ($i as $k2 => $v2) { if ($k2 === 'm') { break; } }
        $i->y++;
    }
    echo $i->y, "\n-- by reference\n";
    $i = new $c('P1D');
    $i->own = 1;
    $n = 10;
    foreach ($i as $k => &$v) {
        show($k, $v);
        $v = $n++;
        if ($k === 'y') { $i->d = 77; }
    }
    unset($v);
    echo "\n", $i->y, ' ', $i->d, ' ', $i->own, "\n";
}

echo "-- from a string\n";
$i = DateInterval::createFromDateString('3 days');
foreach ($i as $k => $v) { show($k, $v); }

echo "\n-- array_walk\n";
$i = new DateInterval('P1D');
array_walk($i, function (&$v, $k) { echo $k, ' '; });
echo "\n";
