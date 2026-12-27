<?php
// _const_string: the flags, the type names, and no notice for a deprecated
// constant.
namespace N;
const NU = null;
#[\Deprecated] const DEP = 's';
const ARR = [1];
const NO = false;
const F = 1.0;
\define('NN', NAN);
\define('INFI', -INF);
\define('RES', \STDIN);
\set_error_handler(fn($n, $m) => print("[$n] $m\n"));
foreach (['N\NU', 'N\DEP', 'N\ARR', 'N\NO', 'N\F', 'NN', 'INFI', 'NAN', 'E_STRICT', 'MT_RAND_PHP', 'FILTER_SANITIZE_STRING', 'STDIN', 'RES', 'PHP_SAPI', 'E_ALL', 'TRUE'] as $c) {
    $r = new \ReflectionConstant($c);
    echo $r;
    \var_dump($r->isDeprecated());
    $v = $r->getValue();
    echo \gettype($v), "\n";
}
