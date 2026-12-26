<?php
// The locale arguments are paths to php's parameter parsing: a NUL byte in
// one is reported before a later argument of a wrong type.
$bad = new stdClass;
$calls = [
    ['locale_filter_matches', "a\0b", $bad],
    ['locale_filter_matches', 'a', "a\0b", $bad],
    ['locale_get_display_keyword', "a\0b", $bad],
    ['locale_get_display_keyword_value', 'a', "a\0b", $bad],
    ['locale_get_display_language', "a\0b", $bad],
    ['locale_get_display_name', "a\0b", $bad],
    ['locale_get_display_region', "a\0b", $bad],
    ['locale_get_display_script', "a\0b", $bad],
    ['locale_get_display_variant', "a\0b", $bad],
    ['locale_lookup', [], "a\0b", $bad],
    ['locale_lookup', [], 'a', false, "a\0b"],
    ['grapheme_strpos', 'a', 'a', 0, "a\0b"],
];
foreach ($calls as $args) {
    $f = array_shift($args);
    try {
        $f(...$args);
    } catch (Error $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
