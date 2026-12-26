<?php
function run(callable $c) {
    try {
        var_dump($c());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
run(fn() => printf("%s-%d\n", 'a', 5));
run(fn() => printf("plain\n"));
printf("%s\n", 'unused');
run(fn() => sprintf("%s-%d", 'a', 5));
run(fn() => array_map(f(...), [1]));
foreach ([1, true, null, STDIN] as $v) {
    run(fn() => array_map(f(...), $v));
}
