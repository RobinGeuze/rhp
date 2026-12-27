<?php
// Arrays that contain themselves, by value and by reference.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
foreach ([['é'], [1], ['k' => ['x', 'é']]] as $a) {
    $t = &$a; $a[] = $t;
    var_dump(mb_convert_variables('UTF-8', 'ISO-8859-1', $a));
    var_dump(mb_convert_variables('UTF-8', ['ASCII', 'ISO-8859-1'], $a));
    unset($a, $t);
    $a = ['é']; $a['x']['y'] = &$a;
    var_dump(mb_convert_variables('UTF-8', 'ISO-8859-1', $a));
    unset($a);
}
$b = ["\xe9"]; $c = [$b, $b, [], []];
var_dump(mb_convert_variables('UTF-8', 'ISO-8859-1', $c), $c === [['é'], ['é'], [], []], $b === ["\xe9"]);
