<?php
// "auto", "pass" and encoding names match whole, not as a prefix.
foreach (['aut', 'auto', 'a', '', 'UTF-', 'UTF-8,', 'AUTO, UTF-8'] as $list) {
    foreach ([
        'detect' => fn() => mb_detect_encoding('abc', $list),
        'convert' => fn() => mb_convert_encoding('abc', 'UTF-8', $list),
        'convert array' => fn() => mb_convert_encoding('abc', 'UTF-8', [$list]),
    ] as $what => $f) {
        try {
            echo "$what '$list': ";
            var_dump($f());
        } catch (ValueError $e) {
            echo $e->getMessage(), "\n";
        }
    }
}
foreach (['pas', 'p', 'pass'] as $name) {
    try {
        var_dump(mb_http_output($name));
    } catch (ValueError $e) {
        echo $e->getMessage(), "\n";
    }
}
var_dump(mb_http_output());
