<?php
// The line a warning about an argument of a call over several lines has: a
// variable sent to a function php does not know yet has that of the list.
set_error_handler(function($n,$m,$f,$l){ echo "$m:$l\n"; });
later(
    1,
    $u,
    $v
);
function early($a, $b, $c = 0) {}
early(
    1,
    $u,
    $v
);
early($u,
    1,
    $v
);
later(1,
    @$u,
    strlen(
       $v
    )
);
class Known { function m(...$a) {} }
$o = new Known;
$o->m(
    1,
    $u,
    $v);
\strlen(
   $u
);
later
(
   1,
   $u,
   2);
unknownlater::m(
   1, $u);
class unknownlater { static function m(...$a) {} function __construct(...$a) {} }
later(a:
   $u, b:
   $v);
$f = 'later';
$f(
  $u,
  $v
);
if (1) { function cond(...$a) {} }
cond(
  1,
  $u
);
later($u[
   'x'],
   $o
     ->nope,
   $o->m(
     $u));
function later(...$a) {}
function lin() { echo debug_backtrace()[0]['line'], "\n"; return 1; }
strlen(
  $u
);
strlen(
  null
);
try { count(
  $u
); } catch (TypeError $e) { echo $e->getLine(), "\n"; }
call_user_func(
  'lin',
  1
);
call_user_func_array(
  'lin',
  [1,
   2]
);
strtolower(
  null
);
trim(
  null,
  'x'
);
str_replace(
  null, 'x',
  'y'
);
$x = strval(
  [1]
);
intval(
  new stdClass
);
htmlspecialchars(
  null
);
