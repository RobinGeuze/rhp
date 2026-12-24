<?php
// __FUNCTION__ and __METHOD__ in a default value that is not a constant.
namespace N;
function f($a, $b = [__FUNCTION__, __METHOD__, UNKNOWN]) { return $b; }
class C {
    function m($a, $b = [__FUNCTION__, __METHOD__, __CLASS__, UNKNOWN]) { return $b; }
}
trait T {
    static function t($a, $b = [__FUNCTION__, __METHOD__, __CLASS__, __TRAIT__, UNKNOWN]) { return $b; }
}
class U { use T; }
const UNKNOWN = 5;
define('N\LATE', 6);
$g = fn($a, $b = [__NAMESPACE__, LATE]) => $b;
foreach ([f(1), f(?, ...)(1), (new C)->m(1), (new C)->m(?, ...)(1), U::t(1), U::t(?, ...)(1), $g(1), $g(?, ...)(1)] as $x)
    echo json_encode($x), "\n";

// A Closure as $this.
$cl = function (int $a) {};
foreach ([$cl->bindTo(?), $cl->bindTo(...), $cl->call(?, ...)] as $f) {
    $r = new \ReflectionFunction($f);
    var_dump($r->getClosureThis() === $cl, $r->getClosureScopeClass()?->name, $r->getClosureUsedVariables());
    ob_start();
    var_dump($f);
    echo substr_count(ob_get_clean(), '["this"]=>'), "\n";
}

// A constant in the default value of an internal function: line 1.
function line($f) { $r = new \ReflectionFunction($f); return $r->getStartLine() . '-' . $r->getEndLine(); }
echo line(array_filter(?, null, ...)), ' ', line(array_filter(?, null, ?)), ' ', line(round(?, ...)), ' ',
    line(count(?, ...)), ' ', line(count(?)), ' ', line(htmlspecialchars(?, ...)), ' ', line(normalizer_normalize(?, ...)), "\n";
