<?php
// Fetching a WeakMap element for writing creates it.
ob_start(fn($out) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $out));
$k = new stdClass; $l = new stdClass; $m = new WeakMap; $i = 0;
$m[$k] =& $i; $i++; var_dump($m[$k], count($m));
$m[$l][] = 1; $m[$l]['x']['y'] = 2; var_dump($m[$l], count($m));
$n = new stdClass; $r =& $m[$n]; var_dump($r, count($m)); $r = 5; var_dump($m[$n]);
$o = new stdClass;
foreach ([fn() => $m[$o], fn() => $m[$o] ?? 'none', fn() => $m[$o]++] as $f) {
    try { var_dump($f()); } catch (Error $e) { echo $e->getMessage(), "\n"; }
}
try { unset($m[$o]['a']); } catch (Error $e) { echo $e->getMessage(), "\n"; }
try { $m['a'][] = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
var_dump(count($m)); unset($l, $o); var_dump(count($m));
