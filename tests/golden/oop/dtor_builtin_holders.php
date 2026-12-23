<?php
// Builtins that keep a value from an earlier call: replacing or dropping it
// runs the destructor when the builtin returns.
class D {
    function __construct(public $n) {}
    function __destruct() { echo "~$this->n\n"; }
    function h() { return true; }
}
class X { public static $s; public static $t; }

echo "-- error and exception handlers\n";
set_error_handler([new D(1), 'h']);
restore_error_handler();
echo "a\n"; echo "b\n";
set_exception_handler([new D(2), 'h']);
restore_exception_handler();
echo "a\n"; echo "b\n";

echo "-- static properties through reflection\n";
X::$s = new D(3);
(new ReflectionProperty('X', 's'))->setValue(null, 1);
echo "a\n"; echo "b\n";
X::$s = [new D(4)];
(new ReflectionClass('X'))->setStaticPropertyValue('s', 1);
echo "a\n"; echo "b\n";
$r = new D(5);
X::$t = &$r;
(new ReflectionProperty('X', 't'))->setValue(null, 1);
echo "a\n"; echo "b\n";

echo "-- stream contexts\n";
stream_context_set_default(['x' => ['y' => new D(6)]]);
stream_context_set_default(['x' => ['y' => 1]]);
echo "a\n"; echo "b\n";
$c = stream_context_create(['x' => ['y' => new D(7)]]);
stream_context_set_option($c, 'x', 'y', 1);
echo "a\n"; echo "b\n";
stream_context_set_params($c, ['notification' => [new D(8), 'h']]);
stream_context_set_params($c, ['notification' => 'strlen']);
echo "a\n"; echo "b\n";

echo "-- an output callback does not run the destructor\n";
set_error_handler([new D(9), 'h']);
restore_error_handler();
ob_start([new D(10), 'h']);
ob_end_clean();
echo "a\n"; echo "b\n";
