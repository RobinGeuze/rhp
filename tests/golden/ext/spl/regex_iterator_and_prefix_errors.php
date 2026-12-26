<?php
foreach (['/(/', 'x', '', '/a/Z'] as $re) {
    try { new RegexIterator(new ArrayIterator([]), $re); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
}
$t = new RecursiveTreeIterator(new RecursiveArrayIterator([1]));
foreach ([-1, 6] as $p) { try { $t->setPrefixPart($p, 'x'); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
foreach ([fn() => stream_context_create([], ['notification' => 'nofn']), fn() => stream_context_set_params(stream_context_create(), ['notification' => 'nofn'])] as $f) {
    try { $f(); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
}
