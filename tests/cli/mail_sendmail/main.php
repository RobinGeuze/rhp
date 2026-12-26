<?php
// mail() and error_log() type 1 through a sendmail that prints what it gets:
// the header block, and the arguments. An empty sendmail_path or
// mail.force_extra_parameters counts as unset.
function t($f) {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
    flush();
}
t(fn() => mail("a", "b", "c", ["X-A" => ["a", "b\r\n c"], "Cc" => "d"]));
t(fn() => mail("a", "b", "c", []));
t(fn() => mail("a", "b", "c", [], "-x 'y"));
t(fn() => error_log("hey\0you", 1, "me"));
t(fn() => error_log("hey", 1, "me", "X-B: y"));
t(fn() => @error_log("hey", 1, "me", "X-B: y\n\nz"));
// The end of a header string is trimmed, a form feed included.
t(fn() => mail("a", "b", "c", "X-B: y\f"));
t(fn() => mail("a", "b", "c", "\f"));
