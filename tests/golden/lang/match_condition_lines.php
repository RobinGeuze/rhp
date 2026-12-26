<?php
// Where an undefined subject is reported: php folds the constant conditions first.
set_error_handler(function($n,$m,$f,$l){ echo "$l $m\n"; });
var_dump(match ($u) {
    null => 'null',
});
var_dump(match ($u) {
    PHP_EOL => 1, default => 2,
});
var_dump(match ($u) {
    strlen('a') => 1, default => 2,
});
var_dump(match ($u) {
    false,
    'x' => 1, default => 2,
});
var_dump($u
  === null, $u
  === 'x');
var_dump(
  $u ===
    null, $u .
    'x', [$u,
    3], $u ??
    $v, $u ==
    null);
if ($u
  === 1) {}
$x = $u
  ? 1
  : 2;
$x = $u
  . 1;
$x = $u
  + null;
