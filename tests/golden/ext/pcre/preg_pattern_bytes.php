<?php
// The warnings name the byte of the pattern as it is.
ob_start(fn($s) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $s));
foreach (["/a/\xc3\xa9", "\xa4a", "/a/\xff", "\xa4a\xa4i", "{a}\x80", "(a\xff"] as $p) {
    var_dump(preg_match($p, 'A'));
    echo preg_last_error_msg(), "\n";
}
