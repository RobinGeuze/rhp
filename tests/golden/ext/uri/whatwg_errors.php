<?php
// The errors of Uri\WhatWg\Url: their order, where they happened, and what
// the errors parameter and the exceptions get.
use Uri\WhatWg\InvalidUrlException;
use Uri\WhatWg\Url;

function show(?array $errors): string {
    if ($errors === null) {
        return 'null';
    }
    $out = [];
    foreach ($errors as $e) {
        $out[] = $e->type->name . ($e->failure ? '!' : '') . '(' . json_encode($e->context, JSON_INVALID_UTF8_SUBSTITUTE | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES) . ')';
    }
    return '[' . implode(', ', $out) . ']';
}

$base = new Url('https://example.com/a/b?c');
foreach ([
    'https://example.com/', " https:/a.b/ ", "ht\ttps:/a.b/c d", 'https:\\\\a\\b', 'https://u:p@h/', '//h', '/x', 'x', '',
    'https://', 'https://a b/', "https://a\0b/", 'https://a%62.c/', 'https://xn--a/', "https://\u{ad}/", 'https://1..2/', 'https://1.2.3.4.5/',
    'https://1.2.3.400/', 'https://1.2.3.08/', 'https://0x7f.1/', 'https://1.2.3.4./', 'https://[::1', 'https://[:1]/', 'https://[1:2:3:4:5:6:7:8:9]/',
    'https://[1::2::3]/', 'https://[1:2:3!:4]/', 'https://[1:2:3]/', 'https://[1:1:1:1:1:1:1:127.0.0.1]/', 'https://[ffff::.0.0.1]/',
    'https://[ffff::127.0.0.4000]/', 'https://[ffff::127.0.0]/', 'foo://a^b/', 'https://h:x/', 'https://h:65536/', 'file:c:/x', 'file://c:/x', 'file://h:1/',
    'foo:bar', 'mailto:a@b', "https://h/%zz\u{fdd0}#a`b", "https://h/\xff",
] as $text) {
    foreach ([null, $base] as $b) {
        $url = Url::parse($text, $b, $errors);
        echo json_encode($text, JSON_INVALID_UTF8_SUBSTITUTE), $b ? ' with a base' : '', ': ', $url?->toAsciiString() ?? '-', ' ', show($errors), "\n";
        $soft = 'untouched';
        try {
            new Url($text, $b, $soft);
            assert($soft == $errors);
        } catch (InvalidUrlException $e) {
            echo '  ', $e->getMessage(), ' ', $e->errors == $errors ? 'same errors' : show($e->errors), ', soft ', show($soft), "\n";
        }
    }
}

echo "-- resolve\n";
var_dump($base->resolve("\\d\\e", $soft)->toAsciiString(), show($soft));
try {
    $base->resolve('https://[', $soft);
} catch (InvalidUrlException $e) {
    var_dump($e->getMessage(), show($e->errors), $soft, $e->getCode(), $e->getPrevious());
}

echo "-- writes\n";
$url = new Url('https://user:pass@example.com:8080/p?q#f');
foreach (['Scheme' => ['', '1', 'foo', 'file'], 'Host' => ['', 'a b', '[1', '1.2.3.400', 'a/b'], 'Port' => [-1, 65536], 'Username' => ["\0"], 'Path' => ['?#']] as $name => $values) {
    foreach ($values as $value) {
        try {
            echo $name, ' ', json_encode($value), ' ', $url->{"with$name"}($value)->toAsciiString(), "\n";
        } catch (InvalidUrlException $e) {
            echo $name, ' ', json_encode($value), ' ', $e->getMessage(), ' ', show($e->errors), "\n";
        }
    }
}

echo "-- references with a type\n";
class T {
    public int $int = 1;
    public ?array $array = null;
    public static string $s = 's';
}
$t = new T;
var_dump(Url::parse(' https://a', null, $t->array)?->toAsciiString(), count($t->array));
foreach (['https://a', 'https://['] as $text) {
    try {
        var_dump(Url::parse($text, null, $t->int));
    } catch (TypeError $e) {
        echo $e->getMessage(), "\n";
    }
    try {
        new Url($text, null, T::$s);
    } catch (Error $e) {
        for (; $e; $e = $e->getPrevious()) {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        }
    }
}
var_dump($t->int, T::$s);

echo "-- objects\n";
Url::parse(' https:/a', null, $errors);
var_dump($errors);
$url = Url::parse('https://a');
try {
    $url->__construct('https://b');
} catch (Error $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}
