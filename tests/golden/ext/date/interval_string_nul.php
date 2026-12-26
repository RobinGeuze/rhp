<?php
// The messages about a relative string show all of it, NUL bytes included.
set_error_handler(function ($no, $msg) { echo "E$no: ", addcslashes($msg, "\0"), "\n"; return true; });
foreach (["foo\0bar", "monday\0 next", "2020-01-01\0", "noon\0x", "1 day\0"] as $s) {
    try {
        echo DateInterval::createFromDateString($s)->d, "\n";
    } catch (Exception $e) {
        echo $e::class, ': ', addcslashes($e->getMessage(), "\0"), "\n";
    }
    var_dump((bool) date_interval_create_from_date_string($s));
    try {
        $data = serialize(['from_string' => true, 'date_string' => $s]);
        echo unserialize('O:12:"DateInterval"' . substr($data, 1))->d, "\n";
    } catch (Error $e) {
        echo $e::class, ': ', addcslashes($e->getMessage(), "\0"), "\n";
    }
}
