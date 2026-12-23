<?php
// Lines of conversions, of parameter errors and of array_map()'s calls when
// the code spans several lines.
set_error_handler(function ($n, $m, $f, $l) { echo "$m @$l\n"; return true; });
class S { function __toString() { echo '__toString @', debug_backtrace()[0]['line'], "\n"; return 's'; } }
class K { static function m($x) { echo "m($x) @", debug_backtrace()[0]['line'], "\n"; } }
function run($f) {
    try {
        $f();
    } catch (Throwable $e) {
        echo get_class($e), ' @', $e->getLine(), "\n";
    }
}
function p(
    #[SensitiveParameter]
    int $x,
    /** doc */
    ?string
    $y = null,
) {}
class C {
    function __construct(
        #[SensitiveParameter]
        public readonly
        int
        $x,
        protected
        string $s = 'a',
    ) {}
}
run(fn() => p('a'));
run(fn() => p(1, []));
run(fn() => p());
run(fn() => new C('x'));
run(fn() => new C(1, []));
$s = new S;
$r = sprintf("%s %s",
    'x',
    $s);
$r = sprintf(
    '%s-%s', $s,
    [
        1,
        $s
    ]);
printf("%s %d\n",
    $u1,
    $u2 ?? 1
);
$n = printf("%s\n",
    $s);
array_map(
    K::m(...),
    ['a', 'b'],
);
$m = 'm';
array_map(
    K::{$m}(...),
    [
        'a' => 1,
    ]
);
$one = 1;
array_map(K::m(...),
    [$one,
     2]);
