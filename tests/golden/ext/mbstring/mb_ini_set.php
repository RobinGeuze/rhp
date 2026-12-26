<?php
// The handlers of the mbstring.* directives at run time.
foreach ([
    "ini_set('mbstring.language','ko')",
    "mb_language()",
    "ini_set('mbstring.detect_order','auto')",
    "ini_get('mbstring.detect_order')",
    "ini_set('mbstring.detect_order',',')",
    "mb_language()",
    "ini_get('mbstring.language')",
    "ini_set('mbstring.language','zz')",
    "ini_get('mbstring.language')",
    "ini_set('mbstring.http_output_conv_mimetypes','(')",
    "ini_set('mbstring.http_input','UTF-8')",
    "ini_restore('mbstring.http_input')",
    "ini_restore('mbstring.language')",
    "mb_language()",
    "ini_set('mbstring.substitute_character','long')",
    "mb_substitute_character()",
    "ini_restore('mbstring.substitute_character')",
    "mb_substitute_character()",
] as $c) {
    echo "== $c\n";
    try {
        var_dump(@eval("return $c;"));
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
    if ($e = error_get_last()) {
        echo $e['message'], "\n";
        error_clear_last();
    }
}

echo "== a restored internal_encoding or default_charset\n";
foreach (['internal_encoding', 'default_charset', 'output_encoding', 'input_encoding'] as $name) {
    foreach (['SJIS', 'bogus'] as $value) {
        @ini_set($name, $value);
        echo $name, ' ', mb_internal_encoding(), ' ', mb_http_output(), ' ', mb_http_input('L'), ' ', mb_strlen("\u{e9}"), "\n";
        @ini_restore($name);
        echo $name, ' ', mb_internal_encoding(), ' ', mb_http_output(), ' ', mb_http_input('L'), ' ', mb_strlen("\u{e9}"), "\n";
    }
}
