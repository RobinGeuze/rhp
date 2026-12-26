<?php
// Uri\WhatWg\Url: components, serialization, equivalence, resolution.
use Uri\UriComparisonMode;
use Uri\WhatWg\Url;
use Uri\WhatWg\UrlPercentEncodingMode;
use function Uri\WhatWg\url_percent_encode;

foreach (['HTTPS://us er:p%41ss@BÜCHER.example:0443/a/./b/../c d?q=\'"#f f', 'https://@h', 'https://:@h', 'https://:p@h', 'http://0x7f.1:80/', 'http://[2001:DB8:0:0::1]:81',
    'file:///C|/x', 'file://host/x', 'mailto:a@b', 'foo://', 'foo:/a', 'foo:///', 'foo://h%41', 'foo:a b ?q ', 'data:text/plain,x#', 'https://xn--bcher-kva.xn--zzzzz'] as $text) {
    $url = new Url($text);
    var_dump($url, $url->toAsciiString(), $url->toUnicodeString(), $url->getUnicodeHost(), $url->getHostType(), $url->isSpecialScheme());
}

echo "-- resolve\n";
$base = new Url('https://u:p@example.com:81/a/b/c?q#f');
foreach (['', '#g', '?r', 'd', './../d', '/d', '//h', '//h:443/x', 'https:e', 'http:e', 'foo:e', "\\\\h\\x"] as $text) {
    echo $text, ' => ', $base->resolve($text)->toAsciiString(), "\n";
}

echo "-- with\n";
$url = new Url('https://example.com');
$b = $url->withUsername('a:b')->withPassword('c@d')->withHost("ex\u{e4}mple.org")->withPort(443)->withPath('x/../y?z')->withQuery('?a=b#c')->withFragment('#d');
var_dump($b->toAsciiString(), $b->toUnicodeString(), $url->toAsciiString());
var_dump($b->withUsername(null)->withPassword(null)->withQuery(null)->withFragment(null)->withPort(8080)->withScheme('http')->toAsciiString());
var_dump($b->withQuery('')->toAsciiString(), $b->withFragment('')->toAsciiString());

echo "-- equals\n";
$a = new Url('https://example.com#a');
$c = clone $a;
var_dump($a->equals($c), $a->equals(new Url('HTTPS://EXAMPLE.com:443/')), $a->equals(new Url('https://example.com/'), UriComparisonMode::IncludeFragment), $a == $c);

echo "-- serialize\n";
$s = serialize($b);
var_dump($s, unserialize($s)->equals($b, UriComparisonMode::IncludeFragment));
var_export($a);
echo "\n";
foreach (['O:14:"Uri\WhatWg\Url":0:{}', 'O:14:"Uri\WhatWg\Url":2:{i:0;a:1:{s:3:"uri";s:3:"foo";}i:1;a:0:{}}', 'O:14:"Uri\WhatWg\Url":2:{i:0;a:1:{s:3:"uri";s:9:"https://a";}i:1;a:1:{s:1:"x";i:1;}}'] as $s) {
    try {
        var_dump(unserialize($s));
    } catch (Exception $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}

echo "-- url_percent_encode\n";
foreach (UrlPercentEncodingMode::cases() as $mode) {
    echo $mode->name, ' ', url_percent_encode(" !\"#$%&'()*+,-./09:;<=>?@AZ[\\]^_`az{|}~\0\x7f\u{e9}\xff", $mode), "\n";
}
var_dump(url_percent_encode('', UrlPercentEncodingMode::Path));
try {
    url_percent_encode('', 1);
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
echo new ReflectionFunction('Uri\WhatWg\url_percent_encode');

echo "-- traces\n";
try {
    $url->withPassword([]);
} catch (TypeError $e) {
    echo $e->getMessage(), "\n", preg_replace('/.*golden./', '', $e->getTraceAsString()), "\n";
}
