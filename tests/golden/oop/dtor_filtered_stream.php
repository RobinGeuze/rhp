<?php
// A frame's variables go in order: a filtered stream's filter runs before or
// after a destructor as the stream was released before or after the object.
class D {
    function __construct(public $n) {}
    function __destruct() { echo "~$this->n\n"; }
}
class FL extends php_user_filter {
    function filter($in, $out, &$consumed, bool $closing): int { echo "filter\n"; return PSFS_PASS_ON; }
}
stream_filter_register('fl', 'FL');
function a() { $fp = fopen('php://memory', 'w+'); stream_filter_append($fp, 'fl'); $d = new D(1); echo "x\n"; }
a(); echo "end\n";
function b() { $d = new D(1); $fp = fopen('php://memory', 'w+'); stream_filter_append($fp, 'fl'); echo "x\n"; }
b(); echo "end\n";
function c() { $fp = fopen('php://memory', 'w+'); stream_filter_append($fp, 'fl'); $d = new D(1); $e = [new D(2)]; $fp = null; echo "x\n"; $d = 1; echo "y\n"; }
c(); echo "end\n";
function d() { $d = new D(1); $e = [new D(2)]; $fp = fopen('php://memory', 'w+'); stream_filter_append($fp, 'fl'); echo "x\n"; }
d(); echo "end\n";
