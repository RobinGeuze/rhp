<?php
// What a collection needs for itself is not the script's memory: neither its
// peak nor its limit sees it.

function graph(int $n): array
{
    $all = [];
    for ($i = 0; $i < $n; $i++) {
        $o = new stdClass;
        $o->list = [[$i], [$o]];
        $all[] = $o;
    }
    return $all;
}

$all = graph(4000);
memory_reset_peak_usage();
$before = memory_get_usage();
var_dump(gc_collect_cycles());
var_dump(memory_get_peak_usage() - $before < 50000);
var_dump(abs(memory_get_usage() - $before) < 50000);

// Garbage: its memory comes back, and nothing else is given back with it.
unset($all[0]);
$kept = memory_get_usage();
$more = graph(3000);
unset($more);
memory_reset_peak_usage();
$full = memory_get_usage();
var_dump(gc_collect_cycles());
var_dump(memory_get_peak_usage() - $full < 50000);
var_dump(abs(memory_get_usage() - $kept) < 50000);

// Again and again, the count stays right.
for ($i = 0; $i < 20; $i++) {
    graph(500);
    gc_collect_cycles();
}
var_dump(abs(memory_get_usage() - $kept) < 50000);
