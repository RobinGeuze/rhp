<?php
// Every getter of Uri\Rfc3986\Uri, parse() and resolve(), over texts that
// combine odd parts; then each with-er and UriBuilder setter with odd values.
use Uri\Rfc3986\{Uri, UriBuilder};

function show(callable $f): mixed
{
    try {
        $v = $f();
        echo ' ', match (true) {
            $v instanceof Uri => '<' . $v->toRawString() . '>',
            $v instanceof UnitEnum => $v->name,
            default => json_encode($v, JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE),
        };
        return $v;
    } catch (Exception $e) {
        echo ' ', $e->getMessage();
        return null;
    }
}

$texts = ['', '#', '?', '/', '//', '///', '//@', '//:', '//@:', '//:@h:', 'x:', 'x:/', 'x://', 'x:///', ':', '1:', 'a:b:c', './a:b', '../..//x', '/./a/../..//b/',
    'HTTP://U%41:%7ep:q@%48.Ex:0080/%7E/./%2e%2E/x%2f?%41%2f#%41%2F', 'http://[::1]:1', 'http://[1:2::3.4.5.6]', 'http://[FE80::aB]', 'http://[v1F.a:b]/',
    'http://[::1', 'http://[]', 'http://[v.x]', 'http://1.2.3.4', 'http://256.1.1.1', 'http://01.2.3.4', 'http://h:9223372036854775807', 'http://h:9223372036854775808',
    'http://h:00000000000000000000000001', 'http://h:-1', "a\0b", 'a b', "\u{e9}", '%C3%A9', '%', '%4', '%zz', 'a[b', '?a[b]', '#a#b', '?a?b', 'a\\b', 'a|b', "!$&'()*+,;=", '//h!$&()', 'urn:a:b?c', 'mailto:a@b'];
$base = new Uri('http://u:p@Base.example:81/a/b/c?q#f');
foreach ($texts as $text) {
    echo json_encode($text), ':';
    $uri = show(fn() => new Uri($text));
    show(fn() => $base->resolve($text));
    if ($uri) {
        foreach (get_class_methods($uri) as $method) {
            if (str_starts_with($method, 'get') || $method === 'toString') {
                echo ' ', $method, '=';
                show(fn() => $uri->$method());
            }
        }
        show(fn() => $uri->equals(new Uri($uri->toString())));
        show(fn() => unserialize(serialize($uri)));
    }
    echo "\n";
}

$values = [null, '', 'http', '1x', 'u:p', 'a b', '[::1]', '[::1', '[v1.x]', '[]', 'h.x', '1.2.3.4', '%41', '%4', '/a/../b', 'a:b', '//x', '/x', 'x/y', '?', '#', "a\0b", '@'];
$uris = [new Uri(''), new Uri('x:y'), $base, new Uri('//h'), new Uri('//h/p')];
foreach (['Scheme', 'UserInfo', 'Host', 'Port', 'Path', 'Query', 'Fragment'] as $what) {
    foreach ($what === 'Port' ? [null, 0, 80, -1, PHP_INT_MAX] : $values as $value) {
        if ($what === 'Path' && $value === null) {
            continue;
        }
        echo $what, ' ', json_encode($value), ':';
        foreach ($uris as $uri) {
            show(fn() => $uri->{"with$what"}($value));
        }
        echo ' |';
        foreach ([new UriBuilder(), (new UriBuilder())->setHost('h'), (new UriBuilder())->setScheme('s')] as $builder) {
            show(fn() => $builder->{"set$what"}($value)->build());
            show(fn() => $builder->build($base));
        }
        echo "\n";
    }
}
var_dump($base->equals($base->withFragment('other')), $base->equals($base->withFragment('other'), \Uri\UriComparisonMode::IncludeFragment));
