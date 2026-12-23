<?php
// A write that fails releases its key and operand when it throws.
class D {
    function __construct(public $n) {}
    function __destruct() { echo "~$this->n\n"; }
}
function idle() { $b = []; for ($i = 0; $i < 3; $i++) { $b[$i] = "v$i"; $b[$i] = 1; } unset($b[0]); }

function f() {
    $a = ['x' => []];
    try { $a[new D(1)] .= 1; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
    $e = null; idle(); echo "1\n";
    try { $a['x'][new D(2)] += 1; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
    $e = null; idle(); echo "2\n";
    try { $a[new D(3)] = 1; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
    $e = null; idle(); echo "3\n";
    try { $a[new D(4)]++; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
    $e = null; idle(); echo "4\n";
    $w = new WeakMap;
    $k = new D(5);
    $w[$k] = 1;
    try { $w[$k] -= []; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
    $e = null; $k = null; idle(); echo "5\n";
}
f();
$g = [];
try { $g[new D(6)] .= 1; } catch (TypeError) { echo "caught\n"; }
$h[0] = 1; echo "1\n"; $h[0] = 2; unset($h[0]);
echo "end\n";
