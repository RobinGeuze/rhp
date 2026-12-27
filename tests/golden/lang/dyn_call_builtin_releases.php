<?php
// The arguments of a builtin called through a value go when it returns.
class D
{
    public function __construct(public $n) {}
    public function __destruct() { echo "~{$this->n} "; }
}
$callables = [
    'is_object', 'gettype', 'array_filter', is_object(...), gettype(...), print_r(...),
    ['Closure', 'fromCallable'],
];
$callers = [
    'closure' => function ($c) { $r = $c(new D(1)); return 5; },
    'closure, unused' => function ($c) { $c(new D(2)); },
    'arrow' => fn($c) => [$c(new D(3)), print('. ')],
    'in an array' => function ($c) { $r = $c([new D(4)]); return 5; },
    'held' => function ($c) { $x = new D(5); $r = $c($x); $x = null; echo ', '; return 5; },
    'unpacked' => function ($c) { $r = $c(...[new D(6)]); echo ', '; return 5; },
];
function by_function($c) { $r = $c(new D('f')); return 5; }
class M { static function s($c) { $r = $c(new D('m')); return 5; } }
foreach ($callables as $k => $c) {
    ob_start(fn() => '');
    ob_end_clean();
    foreach ($callers as $what => $caller) {
        for ($i = 0; $i < 2; $i++) {
            try {
                $caller($c === 'x' ? null : $c);
            } catch (TypeError $e) {
                $e = null;
                echo 'E ';
            }
            echo "| ";
        }
        echo "$k $what\n";
    }
    if ($k < 6 && $k != 2) {
        for ($i = 0; $i < 2; $i++) {
            by_function($c);
            echo '| ';
            M::s($c);
            echo '| ';
        }
    }
    echo "\n";
}
$c = is_object(...);
$r = [$c(new D('main')), print("second\n")];
$c = [function ($a) { return 1; }, 'call'];
$r = [$c(new D('this'), new D('arg')), print("second\n")];
echo "end\n";
