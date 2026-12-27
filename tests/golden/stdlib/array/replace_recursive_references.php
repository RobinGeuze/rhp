<?php
// array_replace_recursive() after array_walk_recursive(), and its recursion check.
$a = ['x' => ['y' => ['z' => ['w' => 1]]]];
array_walk_recursive($a, function () {});
echo json_encode(array_replace_recursive($a, $a)), "\n";
$c = $a;
echo json_encode(array_replace_recursive($c, ['x' => ['y' => ['q' => 1]]], $a)), "\n";
function t(array $a, array $b) { try { echo json_encode(array_replace_recursive($a, $b)), "\n"; } catch (Error $e) { echo $e->getMessage(), "\n"; } }
$v = [1, [2]];
$one = ['k' => &$v]; t($one, $one);
$two = ['k' => &$v]; t($one, $two);
$w = &$v; t($one, $two); t($one, ['k' => [5, [6, 7]]]);
$r = ['a' => 1]; $r['self'] = &$r; t($r, $r); t(['self' => ['self' => ['self' => 1]]], $r);
$s = ['l' => ['m' => ['n' => 1]]]; t($s, ['l' => $s]); t(['l' => $s, 'm' => $s], ['l' => ['l' => $s['l']]]);
var_dump($v, $one);
