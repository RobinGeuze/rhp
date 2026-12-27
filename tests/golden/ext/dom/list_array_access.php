<?php
// Subclasses of the lists with ArrayAccess: php reads with the lists' own
// handlers and leaves writing to the standard ones.
trait AA {
    function offsetGet($o): mixed { return "get"; }
    function offsetSet($o, $v): void { echo 'set '; var_dump($o, $v); }
    function offsetExists($o): bool { echo "exists\n"; return true; }
    function offsetUnset($o): void { echo 'unset '; var_dump($o); }
}
class L extends DOMNodeList implements ArrayAccess { use AA; }
class M extends DOMNamedNodeMap implements ArrayAccess { use AA; }
class N extends DOMNodeList {}
set_error_handler(function ($n, $m) { echo preg_replace("~^\{closure.*?\}~", "{closure}", $m), "\n"; return true; });
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
$sx = new SimpleXMLElement('<a b="1"><c/></a>');
foreach (['b', 'c', 0, 3] as $k) t(function () use ($sx, $k) { $v = 5; $sx[$k] = &$v; });
foreach ([new L, new M, new N, new DOMNamedNodeMap] as $l) {
    echo '-- ', get_class($l), "\n";
    t(fn() => $l[0]);
    t(fn() => isset($l[0]));
    t(fn() => $l[1] = 2);
    t(fn() => $l['k'] = [3]);
    t(fn() => $l[] = 4);
    t(function () use ($l) { $v = 5; $l[2] = &$v; });
    t(function () use ($l) { unset($l[1]); });
    t(function () use ($l) { unset($l['k']); });
}
