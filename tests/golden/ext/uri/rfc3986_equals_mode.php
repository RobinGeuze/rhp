<?php
// Uri\Rfc3986\Uri::equals() without a mode creates no enum case (the ids of
// later objects show it), and what it takes as a mode. UriBuilder::build()
// with a path that no setter lets in.
use Uri\Rfc3986\{Uri, UriBuilder};
use Uri\UriComparisonMode;

function attempt(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), ' line ', $e->getLine(), "\n", str_replace(__DIR__ . '/', '', $e->getTraceAsString()), "\n";
    }
}

$u = new Uri('http://h/');
$v = new Uri('http://h/#f');
var_dump($u->equals($v), $v->equals(uri: $u), call_user_func([$u, 'equals'], $v), $u->equals(...)($v));
var_dump(new stdClass());

foreach ([null, true, 1, 'ExcludeFragment', [], new stdClass(), \Uri\Rfc3986\UriType::Uri] as $mode) {
    attempt(fn() => $u->equals($v, $mode));
}
attempt(fn() => $u->equals($v, comparisonMode: null));
attempt(fn() => $u->equals(comparisonMode: UriComparisonMode::IncludeFragment, uri: $v));
attempt(fn() => $u->equals(null, null));
attempt(fn() => $u->equals());
attempt(fn() => $u->equals($v, UriComparisonMode::ExcludeFragment, 1));
var_dump($u->equals($v, UriComparisonMode::ExcludeFragment), $u->equals($v, UriComparisonMode::IncludeFragment));
$mode = UriComparisonMode::IncludeFragment;
$r = &$mode;
var_dump($u->equals($v, $mode), $u->equals($v, ...[$r]), $u->equals(?, UriComparisonMode::IncludeFragment)($v), $u->equals(?)($v));
echo new ReflectionMethod($u, 'equals');
$p = new ReflectionParameter([Uri::class, 'equals'], 1);
var_dump($p->getDefaultValue(), $p->getDefaultValueConstantName(), (string) $p->getType(), $p->allowsNull());

foreach (["a\0:", "a:\0", "a\0b", ":", "a/:"] as $path) {
    $b = new UriBuilder();
    (new ReflectionProperty($b, 'path'))->setValue($b, $path);
    attempt(fn() => $b->build()->toRawString());
}
