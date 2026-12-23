<?php
// The undefined value of `$a[k] = $u` is reported after the container's
// own diagnostics.
set_error_handler(function ($n, $m) { echo $m, "\n"; return true; });
function a() { $a = false; $a[1] = $u; var_dump($a); }
function b() { $a = []; $a[1.5] = $u; var_dump($a); }
function c() { $a = []; $a[null] = $u; var_dump($a); }
function d() { $a = []; $a[$k] = $u; var_dump($a); }
function e() { $a = []; $a[] = $u; var_dump($a); }
function f() { $a = [[1]]; $a[0][$k] = $u; var_dump($a); }
function g() { $a = 1; try { $a[0] = $u; } catch (Error $e) { echo $e->getMessage(), "\n"; } var_dump($a); }
function h() { $a = "abc"; try { $a[0] = $u; } catch (Error $e) { echo $e->getMessage(), "\n"; } var_dump($a); }
foreach (['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'] as $f) { echo "-- $f\n"; $f(); }
echo "-- typed reference\n";
class T { public string $x = ''; }
(function () {
    $t = new T;
    $a = ['k' => 1, 2];
    $a['k'] =& $t->x;
    $a[0] =& $t->x;
    foreach (['k', 0, '0'] as $k) {
        try { $a[$k] = $u; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
    }
})();
