<?php
// Uri\Rfc3986\Uri as an object: comparison, copies, casts, serialization,
// errors and their traces.
use Uri\Rfc3986\{Uri, UriBuilder};

set_error_handler(function ($type, $message) { echo "[$type] $message\n"; });

function attempt(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        for (; $e; $e = $e->getPrevious()) {
            echo get_class($e), ' (', $e->getCode(), '): ', $e->getMessage(), ' line ', $e->getLine(), "\n", str_replace(__DIR__ . '/', '', explode("\n", $e->getTraceAsString())[0]), "\n";
        }
    }
}

$uri = new Uri('HTTP://us%65r:p%61ss:x@EX.com:0080/a/../b%7e?q=%41#f%2f');
var_dump($uri, $uri == clone $uri, $uri == new Uri('x:'), $uri <=> clone $uri);
var_dump((array) $uri, get_object_vars($uri), json_encode($uri), isset($uri->host), count((array) $uri));
var_export($uri);
echo "\n";
print_r($uri);
foreach ($uri as $k => $v) {
    echo "never $k\n";
}
attempt(fn() => (string) $uri);
attempt(fn() => $uri->host);
attempt(function () use ($uri) { $uri->host = 1; });
attempt(function () use ($uri) { unset($uri->host); });
attempt(fn() => clone($uri, ['host' => 'x']));
attempt(fn() => $uri->__construct('x:'));
attempt(fn() => $uri->__unserialize([['uri' => 'x:'], []]));
attempt(fn() => (new ReflectionClass(Uri::class))->newInstanceWithoutConstructor());
attempt(fn() => new Uri());
attempt(fn() => new Uri([]));
attempt(fn() => new Uri("a\0b"));
attempt(fn() => Uri::parse('%'));
attempt(fn() => new Uri('b', new Uri('/a')));
attempt(fn() => $uri->withUserInfo('secret^'));
attempt(fn() => $uri->withHost(null));
$plain = $uri->withUserInfo(null);
attempt(fn() => $plain->withHost(null));
attempt(fn() => $uri->withPort(-1));
attempt(fn() => $uri->withPort('x'));
attempt(fn() => $uri->withPath(null));
attempt(fn() => $uri->equals($uri, true));
attempt(fn() => (new UriBuilder())->setUserInfo('secret^'));
attempt(fn() => (new UriBuilder())->setPort(1)->build());
attempt(fn() => (new UriBuilder())->setPath('a:b')->build());

// Serialized forms, right and wrong.
$s = 'O:15:"Uri\Rfc3986\Uri":2:{i:0;a:1:{s:3:"uri";s:3:"x:y";}i:1;a:0:{}}';
var_dump(serialize(new Uri('x:y')) === $s, unserialize($s));
foreach ([
    'O:15:"Uri\Rfc3986\Uri":0:{}',
    'O:15:"Uri\Rfc3986\Uri":1:{i:0;a:1:{s:3:"uri";s:3:"x:y";}}',
    'O:15:"Uri\Rfc3986\Uri":3:{i:0;a:1:{s:3:"uri";s:3:"x:y";}i:1;a:0:{}i:2;i:1;}',
    'O:15:"Uri\Rfc3986\Uri":2:{i:0;a:2:{s:3:"uri";s:3:"x:y";i:0;i:0;}i:1;a:0:{}}',
    'O:15:"Uri\Rfc3986\Uri":2:{i:0;a:1:{s:3:"uri";i:1;}i:1;a:0:{}}',
    'O:15:"Uri\Rfc3986\Uri":2:{i:0;a:1:{s:3:"uri";s:3:"x y";}i:1;a:0:{}}',
    'O:15:"Uri\Rfc3986\Uri":2:{i:0;a:1:{s:3:"uri";s:3:"x:y";}i:1;a:1:{i:0;i:0;}}',
    'O:15:"Uri\Rfc3986\Uri":2:{i:0;a:1:{s:3:"uri";s:3:"x:y";}i:1;i:0;}',
    'a:2:{i:0;s:3:"x:y";i:1;O:15:"Uri\Rfc3986\Uri":2:{i:0;a:1:{s:3:"uri";R:2;}i:1;a:0:{}}}',
    'C:15:"Uri\Rfc3986\Uri":0:{}',
] as $s) {
    try {
        var_dump(unserialize($s));
    } catch (Exception $e) {
        echo $e->getMessage(), "\n";
    }
}

// Copies are independent, and outlive what they came from.
$copies = [];
$u = new Uri('http://a/b?c');
for ($i = 0; $i < 3; $i++) {
    $copies[] = $u = $u->withPath("/p$i")->withQuery(str_repeat((string) $i, 3))->resolve("../r$i?s")->withFragment('f');
}
$weak = WeakReference::create($u);
$c = clone $u;
unset($u);
$copies = array_map(fn($u) => $u->toString(), $copies);
var_dump($copies, $weak->get(), $c->toRawString());
$loop = new stdClass();
$loop->self = $loop;
$loop->uri = $c;
$weak = WeakReference::create($c);
unset($loop, $c);
var_dump(gc_collect_cycles(), $weak->get());

$b = (new UriBuilder())->setScheme('http')->setHost('h')->setUserInfo('u:p')->setPort(0);
var_dump($b, $b->build(), $b->reset() === $b, $b->setPath('../x')->build(new Uri('s://h/a/b/c'))->toString());
