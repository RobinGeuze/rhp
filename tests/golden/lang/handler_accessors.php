<?php
// What the prelude uses for php's object handlers is no method to user code.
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

$n = new BcMath\Number('1');
t(fn() => $n->__get('value'));
t(fn() => $n->__isset('value'));
t(fn() => $n->{'__get'}('value'));
t(fn() => $n->__get(name: 'value'));
t(fn() => $n->__get(...));
t(fn() => [$n, '__get']('value'));
t(fn() => array_map([$n, '__get'], ['value']));
t(fn() => is_callable([$n, '__get']));
t(fn() => method_exists($n, '__get'));
$x = simplexml_load_string('<a><b>1</b></a>');
t(fn() => $x->__get('b'));
t(fn() => $x->offsetGet('b'));
class X extends SimpleXMLElement {
    public function g($n) { return parent::__get($n); }
}
t(fn() => (new X('<a><b>1</b></a>'))->g('b'));
t(fn() => (string) $x->b . (string) $x['c'] . $n->value);
