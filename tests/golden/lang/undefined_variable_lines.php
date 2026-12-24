<?php
// The line of an undefined variable in an expression over several lines.
set_error_handler(function($n,$m,$f,$l){ echo "$l $m\n"; });
function f(...$a) {}
$x = [
  1,
  $u1,
  @$u2,
  'k' => $u3,
  $u4 . 'x',
];
f(1,
  $u5,
  @$u6,
  a: $u7,
);
f(
  -$u8,
  [$u9,
   @$u10],
  $u11
);
$q = $u12
  + $u13
  . $u14;
echo $u15,
  $u16;
$y = $u17 ?
  $u18 :
  $u19;
$o = new stdClass;
$o
  ->a
  ->b;
$z = [
  $o->zz,
  $o
    ->yy,
  $u20[1],
  $u21
     [$u22],
];
return
  $u23;
