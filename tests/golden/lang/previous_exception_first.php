<?php
// The exception an error handler threw exists before the one it becomes the
// previous of.
class A { static function f() {} }
class B extends A { static function f() {} }
set_error_handler(function ($n, $m) { throw new LogicException($m); });
function show(callable $f): void {
    try { $f(); echo "nothing\n"; } catch (Throwable $e) {
        $p = $e->getPrevious();
        echo get_class($e), ': ', $e->getMessage(), ' <- ', $p ? get_class($p) . ': ' . $p->getMessage() : '-', "\n";
        if ($p) { var_dump(spl_object_id($p) < spl_object_id($e)); }
    }
}
show(fn() => Closure::fromCallable(['B', 'parent::g']));
show(fn() => Closure::fromCallable(['B', 'parent::f']));
show(fn() => array_map(['B', 'parent::g'], [1]));
show(fn() => call_user_func(['B', 'parent::g']));
show(fn() => unserialize("O:13:\"Time\\Duration\":1:{i:0;s:5:\"PT99X\";}"));
show(fn() => (new ReflectionClass("Time\\Duration"))->newInstanceWithoutConstructor());
show(fn() => unserialize("O:3:\"GMP\":2:{i:0;s:1:\"x\";i:1;a:0:{}}"));
show(fn() => unserialize("O:13:\"Time\\Duration\":1:{i:0;a:1:{s:1:\"a\";i:1;}}"));
