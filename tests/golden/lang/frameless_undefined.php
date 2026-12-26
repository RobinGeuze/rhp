<?php
// zend_fetch_debug_backtrace lists a frameless call only if none of its
// operands is an undefined variable.
function t(callable $f): void {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ": ", str_replace(__DIR__ . "/", "", $e->getMessage()), " (", basename($e->getFile()), ":", $e->getLine(), ")
";
        foreach ($e->getTrace() as $i => $f) {
            if (($f["function"] ?? "") === "t") { break; }
            $args = array_map(fn($a) => is_object($a) ? get_class($a) : json_encode(is_string($a) ? basename($a) : $a, JSON_INVALID_UTF8_SUBSTITUTE), $f["args"] ?? []);
            foreach (array_keys($args) as $k) { if (is_string($k)) { $args[$k] = "$k: $args[$k]"; } }
            $name = str_contains($f["function"], "{closure") ? "{closure}" : $f["function"];
            echo "  #$i ", isset($f["line"]) ? "line $f[line]" : "[internal]", " ", $f["class"] ?? "", $f["type"] ?? "", $name, "(", implode(", ", $args), ")
";
        }
    }
}

set_error_handler(function ($no, $msg) {
    echo "  $msg\n";
    foreach (debug_backtrace(0, 3) as $f) {
        echo "    ", isset($f['line']) ? "line $f[line]" : "[internal]", " ", str_contains($f['function'], '{closure') ? '{closure}' : $f['function'], "\n";
    }
    return true;
});
t(function () { return in_array($u, $v); });
t(function () { return in_array(1, $v); });
t(function () { $v = null; return in_array(1, $v); });
t(function () { return trim($u); });
t(function () { $u = null; return trim($u); });
t(function () { return str_contains($u, $v); });
t(function () { return str_replace($u, 'x', 'y'); });
t(function () { return implode($u, [1, 2]); });
t(function () { return implode(',', $u ?? [[]]); });
t(function () { return dirname($u); });
t(function () { return array_key_exists($u, [1]); });
t(function () { $u = null; return array_key_exists($u, [1]); });
t(function () { return array_key_exists($u, $v); });
