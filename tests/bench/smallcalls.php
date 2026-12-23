<?php
// Cheap builtins called often (php compiles strlen, count, is_* and
// in_array to opcodes and calls ord, abs and max with a light frame).
function run(int $n): int {
    $s = 'lorem ipsum'; $a = [1, 2, 3]; $t = 0;
    for ($i = 0; $i < $n; $i++) {
        $t += strlen($s) + count($a) + ord($s[$i % 11]);
        if (is_int($t) && !is_string($a)) { $t = max($t, abs($i)) & 0xffffff; }
    }
    return $t;
}
echo run(1000000), "\n";
