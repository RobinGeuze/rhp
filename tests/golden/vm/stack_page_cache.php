<?php
// The pages that returned call frames leave are kept for the next ones, up to 32 (php 8.6). Whole pages, as
// the sizes of the frames themselves are not php's.
function r($n) { return $n ? r($n - 1) : 0; }
function pages($b) { return intdiv(memory_get_usage() - $b + 4096, 262144); }
r(1); $b = memory_get_usage();
r(200); echo pages($b), "\n";
r(200000); echo pages($b), "\n";
r(200000); echo pages($b), "\n";
$c = memory_get_usage(); r(10000); var_dump(memory_get_usage() === $c);
// A fiber has small pages, and a cache of its own.
function kept($b) { return intdiv(memory_get_usage() - $b + 4096, 16384); }
$b = memory_get_usage();
(new Fiber(function () { r(20000); }))->start(); echo kept($b), "\n";
(new Fiber(function () { r(20000); }))->start(); echo kept($b), "\n";
echo intdiv(gc_mem_caches(), 1 << 30), "\n";
