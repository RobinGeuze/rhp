<?php

// A stream context goes, with what its options and its notifier hold, once
// nothing refers to it: no variable and no open stream.

class D
{
    public function __construct(public $n) {}

    public function __destruct()
    {
        echo "~$this->n\n";
    }
}
class W
{
    public $context;
    public $own;

    public function stream_open($p, $m, $o, &$op) { $this->own = new D('wrapper'); return true; }
    public function stream_read($n) { return ''; }
    public function stream_eof() { return true; }
}
stream_wrapper_register('ww', 'W');
$context = fn ($n) => stream_context_create(['ww' => ['d' => new D($n)]]);

$f = fopen('ww://a', 'r', false, $context('user stream'));
echo "opened\n";
fclose($f);
echo "closed\n";
$f = fopen('php://temp', 'r', false, $context('temp stream'));
unset($f);
echo "unset\n";
$c = $context('variable');
$f = fopen('php://memory', 'r', false, $c);
unset($c);
echo "still open\n";
$c = stream_context_get_options($f)['ww']['d']->n ?? 'none';
echo "$c\n";
fclose($f);
echo "closed\n";
$c = $context('unused');
$c = null;
echo "null\n";
for ($i = 0; $i < 3; $i++) {
    $c = $context("loop $i");
    file_get_contents('data:,x', false, $c);
}
$c = stream_context_create();
stream_context_set_option($c, 'http', 'x', new D('option set'));
stream_context_set_option($c, 'http', 'x', 1);
echo "replaced\n";
$d = new D('notifier');
stream_context_set_params($c, ['notification' => function () use ($d) {}]);
unset($d);
echo "params\n";
unset($c);
echo "unset\n";

$c = $context('kept twice');
$e = [$c];
unset($c);
echo "held\n";
$e = [];
echo count(array_filter(get_resources(), fn ($r) => get_resource_type($r) === 'stream-context')), "\n";

// The default one stays.
stream_context_set_default(['ww' => ['d' => new D('default')]]);
echo "end\n";
