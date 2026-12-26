<?php
// Uri\WhatWg\UrlBuilder.
use Uri\WhatWg\InvalidUrlException;
use Uri\WhatWg\Url;
use Uri\WhatWg\UrlBuilder;

function run(string $what, callable $f): void {
    $soft = 'untouched';
    try {
        echo $what, ': ', $f(new UrlBuilder, $soft)->toAsciiString(), ' ', json_encode(array_map(fn($e) => [$e->type->name, $e->context], $soft)), "\n";
    } catch (Error|Exception $e) {
        echo $what, ': ', get_class($e), ': ', $e->getMessage();
        if ($e instanceof InvalidUrlException) {
            foreach ($e->errors as $x) {
                echo ' ', $x->type->name, $x->failure ? '!' : '', '(', $x->context, ')';
            }
        }
        echo ' ', json_encode($soft), "\n";
    }
}

run('nothing', fn($b, &$s) => $b->build(null, $s));
run('scheme', fn($b, &$s) => $b->setScheme('foo')->build(null, $s));
run('special without a host', fn($b, &$s) => $b->setScheme('https')->build(null, $s));
run('file', fn($b, &$s) => $b->setScheme('file')->setPath('/a')->build(null, $s));
run('all', fn($b, &$s) => $b->setScheme('HTTPS')->setUsername('u:')->setPassword('p@')->setHost("b\u{fc}cher.example")->setPort(81)
    ->setPath('/a b/../c?#')->setQuery('?q#')->setFragment('f`')->build(null, $s));
run('reset', fn($b, &$s) => $b->setScheme('https')->setHost('h')->setPort(1)->setQuery('q')->reset()->setScheme('foo')->setPath('x')->build(null, $s));
run('opaque path', fn($b, &$s) => $b->setScheme('mailto')->setPath('a b ')->setQuery('q')->build(null, $s));
run('opaque path with a delimiter', fn($b, &$s) => $b->setScheme('mailto')->setPath('a?b')->build(null, $s));
run('username without a host', fn($b, &$s) => $b->setScheme('foo')->setUsername('u')->build(null, $s));
run('password without a host', fn($b, &$s) => $b->setScheme('foo')->setPassword('u')->build(null, $s));
run('port of a file', fn($b, &$s) => $b->setScheme('file')->setHost('h')->setPort(1)->build(null, $s));
run('late failure', fn($b, &$s) => $b->setScheme('https')->setHost('1.2.3.0x4')->setHost('1.2.3.999')->build(null, $s));

$base = new Url('https://u:p@example.com:81/a/b?q#f');
$file = new Url('file:///C:/a/b');
$opaque = new Url('mailto:x?q');
foreach (['base' => $base, 'file' => $file, 'opaque' => $opaque] as $name => $url) {
    run("$name, nothing", fn($b, &$s) => $b->build($url, $s));
    run("$name, scheme", fn($b, &$s) => $b->setScheme('foo')->build($url, $s));
    run("$name, host", fn($b, &$s) => $b->setHost('h')->build($url, $s));
    run("$name, username", fn($b, &$s) => $b->setUsername('u')->build($url, $s));
    run("$name, port", fn($b, &$s) => $b->setPort(1)->build($url, $s));
    run("$name, path", fn($b, &$s) => $b->setPath('c d#e?')->build($url, $s));
    run("$name, absolute path", fn($b, &$s) => $b->setPath('//c')->build($url, $s));
    run("$name, backslash", fn($b, &$s) => $b->setPath("\t\\c")->build($url, $s));
    run("$name, query", fn($b, &$s) => $b->setQuery('r')->build($url, $s));
    run("$name, fragment", fn($b, &$s) => $b->setFragment('g')->build($url, $s));
    run("$name, tab and fragment", fn($b, &$s) => $b->setPath("\t")->setFragment('g')->build($url, $s));
}

foreach (['setScheme' => ['', "\t", '1a', "a\tb", 'a:'], 'setHost' => ['', 'a/b', 'a\\b', '[::1]', '[::1', "[\t::g]", 'a b', null], 'setPort' => [-1, 0, 65535, 65536, null]] as $method => $values) {
    foreach ($values as $value) {
        echo $method, ' ', json_encode($value), ': ';
        try {
            $b = new UrlBuilder;
            var_dump($b->$method($value) === $b);
        } catch (InvalidUrlException $e) {
            echo $e->getMessage(), ' ', json_encode($e->errors), "\n";
        }
    }
}

var_dump((new UrlBuilder)->setScheme('a')->setPassword('b')->setPort(1));
class T {
    public static int $int = 1;
}
try {
    (new UrlBuilder)->setScheme('foo')->build(null, T::$int);
} catch (TypeError $e) {
    echo $e->getMessage(), ' ', get_debug_type($e->getPrevious()), "\n";
}
