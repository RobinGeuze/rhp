<?php
// Constructor arguments for a class without a (callable) constructor: only
// positional ones count for newInstance(), and the object made is destructed.
class No { function __destruct() { echo "~No\n"; } }
class Pri { private function __construct() {} function __destruct() { echo "~Pri\n"; } }
class PriC extends Pri {}
function t($l, $f) {
    echo "$l: ";
    try { echo get_class($f()), "\n"; }
    catch (Throwable $e) { do { echo get_class($e), ': ', $e->getMessage(), "\n"; } while ($e = $e->getPrevious()); }
}
foreach (['No', 'Pri', 'PriC', 'Closure', 'Generator', 'stdClass'] as $c) {
    $r = new ReflectionClass($c);
    t("$c ()", fn() => $r->newInstance());
    t("$c (1)", fn() => $r->newInstance(1));
    t("$c (a: 1)", fn() => $r->newInstance(a: 1));
    t("$c []", fn() => $r->newInstanceArgs([]));
    t("$c [a => 1]", fn() => $r->newInstanceArgs(['a' => 1]));
}
