<?php
// A pattern's delimiter is checked with isalnum() in the locale of the
// script: no byte above 0x7f is a letter in "C". (Its own process: the
// locale is the process's.)
foreach (['C', 'POSIX'] as $locale) {
    var_dump(setlocale(LC_CTYPE, $locale) !== false);
    var_dump(preg_match("\xe4a\xe4", 'a'), preg_match("\xaaa\xaa", 'a'), @preg_match('aba', 'b'));
}
