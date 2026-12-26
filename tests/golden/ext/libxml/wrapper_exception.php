<?php
// Once a stream wrapper threw, libxml's errors make no more warnings.
class W {
    public $context;
    function stream_open($p, $m, $o, &$op) { return true; }
    function stream_read($n) { throw new Exception('read'); }
    function stream_eof() { return false; }
    function stream_stat() { return []; }
    function url_stat($p, $f) { return []; }
    function stream_close() {}
}
stream_wrapper_register('thr', 'W');
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
t(fn() => (new DOMDocument)->load('thr://x'));
t(fn() => (new DOMDocument)->loadHTMLFile('thr://x'));
t(fn() => simplexml_load_file('thr://x'));
t(fn() => Dom\XMLDocument::createFromFile('thr://x'));
t(function () { $r = XMLReader::open('thr://x'); return $r->read(); });
libxml_use_internal_errors(true);
t(fn() => (new DOMDocument)->load('thr://x'));
var_dump(count(libxml_get_errors()) > 0);
