<?php
// A SessionHandlerInterface class without create_sid() or validateId() warns
// when it is linked, and is linked even when the error handler throws.
ob_start(fn($out) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $out));
$body = 'function open($p, $n): bool { return true; } function close(): bool { return true; } function read($i): string { return ""; }
 function write($i, $d): bool { return true; } function destroy($i): bool { return true; } function gc($m): int { return 1; }';
eval("class H implements SessionHandlerInterface { $body }");
eval("class HI implements SessionHandlerInterface, SessionIdInterface { $body function create_sid(): string { return 'x'; } }");
eval("class HA implements SessionHandlerInterface { $body function CREATE_SID() { return 'x'; } function validateid(\$i) { return true; } }");
eval("class HT implements SessionHandlerInterface, SessionUpdateTimestampHandlerInterface { $body function validateId(\$i): bool { return true; } function updateTimestamp(\$i, \$d): bool { return true; } }");
eval("class Child extends H { }");
eval("class Again extends H implements SessionHandlerInterface { }");
eval("class Std extends SessionHandler { }");
eval("interface I2 extends SessionHandlerInterface { }");
eval("abstract class Abs implements I2 { }");
set_error_handler(function ($no, $msg) { throw new Exception($msg); });
try {
    eval("class Thrown_ implements SessionHandlerInterface { $body }");
} catch (Exception $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}
var_dump(class_exists('Thrown_', false));
