<?php
// The names echoed in mbstring's errors keep their bytes.
error_reporting(E_ALL & ~E_DEPRECATED);
$x = 'a';
foreach ([
    'mb_strlen' => fn() => mb_strlen('a', "\xff"),
    'list' => fn() => mb_detect_encoding('a', "UTF-8,\xfe"),
    'array' => fn() => mb_convert_encoding('a', 'UTF-8', ['UTF-8', "\xfe\0z"]),
    'variables' => fn() => mb_convert_variables('UTF-8', "\xfd", $x),
    'kana' => fn() => mb_convert_kana('a', "\xe3"),
    'kana flag' => fn() => mb_convert_kana('a', 'y'),
    'language' => fn() => mb_language("\xff"),
    'mime name' => fn() => mb_preferred_mime_name("\xe9"),
    'internal' => fn() => mb_internal_encoding("\xff"),
    'output' => fn() => mb_http_output("\xff"),
    'header' => fn() => mb_encode_mimeheader('a', "\xff"),
    'regex' => fn() => mb_regex_encoding("\xff"),
    'option' => fn() => mb_ereg_match('a', 'a', "\xff"),
] as $what => $f) {
    try {
        var_dump($f());
    } catch (ValueError $e) {
        echo $what, ' ', $e->getLine(), ' ', preg_replace_callback('/[^ -~]/', fn($m) => '\x' . bin2hex($m[0]), $e->getMessage()), "\n";
    }
}

echo "-- mb_ereg_search_init() takes the string before a bad option throws\n";
mb_ereg_search_init('abc', 'c');
try {
    mb_ereg_search_init('hello world and', 'o', 'Q');
} catch (ValueError $e) {
    echo $e->getMessage(), "\n";
}
var_dump(mb_ereg_search_getpos(), mb_ereg_search_setpos(5), mb_ereg_search_pos());

echo "-- an encoding directive ends at its first NUL\n";
ini_set('internal_encoding', "SJIS\0x");
var_dump(mb_internal_encoding());
ini_set('input_encoding', "SJIS\0x");
var_dump(mb_http_input('L'));
