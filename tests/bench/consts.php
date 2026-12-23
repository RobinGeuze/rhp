<?php
// Constants read in a namespaced function: user constants by their own
// name, global ones through the namespace fallback, class constants.
namespace App;
const LIMIT = 7;
\define('BASE', 3);
class Flags { const A = 1; const B = self::A << 2; }
function run(int $n): int {
    $t = 0;
    for ($i = 0; $i < $n; $i++) {
        $t = ($t + LIMIT + BASE + PHP_INT_SIZE + Flags::A + Flags::B) & 0xffffff;
        if ($i === PHP_INT_MAX) { return -1; }
    }
    return $t;
}
echo run(1500000), "\n";
