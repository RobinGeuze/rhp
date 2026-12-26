<?php
// The date parser's messages quote one byte, of UTF-8 text a part of a character.
date_default_timezone_set('UTC');
foreach ([
    fn($t) => new DateTime($t),
    fn($t) => new DateTimeImmutable($t),
    fn($t) => (new DateTime('2020-01-01'))->modify($t),
    fn($t) => date_modify(new DateTime('2020-01-01'), $t),
    fn($t) => DateInterval::createFromDateString($t),
    fn($t) => date_interval_create_from_date_string($t),
    fn($t) => unserialize('O:12:"DateInterval":2:{s:11:"from_string";b:1;s:11:"date_string";s:' . strlen($t) . ':"' . $t . '";}'),
] as $i => $f) {
    foreach (["\xc3\xa9", "2020 \xff x", "\xe2\x82\xac 5\0 days", '@', "1 day \xb5"] as $t) {
        set_error_handler(function ($n, $m) use ($i) {
            echo "$i [$n] ", addcslashes($m, "\0..\x1f\x80..\xff"), "\n";
        });
        try {
            $r = $f($t);
            echo "$i: ", is_object($r) ? get_class($r) : var_export($r, true), "\n";
        } catch (Throwable $e) {
            echo "$i: ", get_class($e), ' ', addcslashes($e->getMessage(), "\0..\x1f\x80..\xff"), "\n";
        }
    }
}
