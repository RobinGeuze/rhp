<?php
// Plain code on a function's own variables (no globals, calls or objects):
// int and float arithmetic, comparisons, a switch and a match.
function ints(int $n): int {
    $t = 0; $y = 3;
    for ($i = 0; $i < $n; $i++) {
        $x = $i + $y;
        if ($x > 100 && $t !== 5) { $t += $x & 255; } else { $t--; }
        switch ($i & 3) { case 0: $t ^= 1; break; case 1: $t += 2; break; case 2: $t -= 3; break; default: $t &= 0xffffff; }
        $y = match ($i % 3) { 0 => 3, 1 => 5, default => 9 };
    }
    return $t;
}
function floats(int $n): float {
    $a = 1.0; $s = 0.0;
    for ($i = 0; $i < $n; $i++) {
        $a = $a * 0.5 + 1.25;
        $s += $a - 0.75;
        if ($s > 1000.0) { $s -= 1000.0; }
    }
    return $s;
}
echo ints(2500000), ' ', round(floats(1500000), 6), "\n";
