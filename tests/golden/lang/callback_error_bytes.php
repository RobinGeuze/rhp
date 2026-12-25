<?php
// Exceptions quote a name that is no UTF-8 as it is.
set_error_handler(function ($n, $m) {
    echo "[$n] ", addcslashes($m, "\x80..\xff"), "\n";
});
$bad = "n\xff\xc3o";
foreach ([
    fn() => preg_replace_callback('/a/', $bad, 'a'),
    fn() => usort($GLOBALS['argv'], $bad),
    fn() => array_map($bad, [1]),
    fn() => call_user_func($bad),
    fn() => set_error_handler($bad),
    fn() => set_exception_handler($bad),
    fn() => set_exception_handler(3),
    fn() => register_shutdown_function("A\xe9::x"),
    fn() => iterator_apply(new ArrayIterator([1]), $bad),
    fn() => Closure::fromCallable($bad),
    fn() => ob_start($bad),
    fn() => header_register_callback($bad),
    fn() => stream_context_create([], ['notification' => $bad]),
    fn() => spl_autoload_register($bad),
    fn() => new CallbackFilterIterator(new ArrayIterator([1]), $bad),
    fn() => array_filter([1], ['ArrayObject', $bad]),
] as $i => $f) {
    try {
        $f();
        echo "$i: no exception\n";
    } catch (Throwable $e) {
        echo "$i: ", get_class($e), ' ', addcslashes($e->getMessage(), "\x80..\xff"), "\n";
    }
}
