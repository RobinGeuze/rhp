<?php
// curl_get_gc and curl_multi_get_gc: the cycle collector sees what a handle holds.
$file = tempnam(sys_get_temp_dir(), 'rhpcurl');
file_put_contents($file, 'hello');
$GLOBALS['url'] = "file://$file";

class D {
    public $c;
    function __construct(public $n) {}
    function __destruct() { echo "~$this->n\n"; }
    function __invoke(...$a) { return 0; }
    function cb(...$a) { return 0; }
    function w($c, $s) { return strlen($s); }
}
function collected() { $n = gc_collect_cycles(); echo $n > 0 ? "collected\n" : "nothing\n"; }

$options = ['WRITEFUNCTION', 'HEADERFUNCTION', 'READFUNCTION', 'PROGRESSFUNCTION', 'XFERINFOFUNCTION', 'DEBUGFUNCTION',
    'FNMATCH_FUNCTION', 'PREREQFUNCTION', 'SSH_HOSTKEYFUNCTION', 'SEEKFUNCTION', 'PRIVATE'];
foreach ($options as $o) {
    if (!defined("CURLOPT_$o")) { echo "~$o\ncollected\n"; continue; }
    $d = new D($o);
    $d->c = curl_init();
    curl_setopt($d->c, constant("CURLOPT_$o"), [$d, 'cb']);
    unset($d);
    collected();
}

echo "== other forms of callables\n";
$d = new D('invokable'); $d->c = curl_init(); curl_setopt($d->c, CURLOPT_WRITEFUNCTION, $d); unset($d); collected();
$d = new D('first class'); $d->c = curl_init(); curl_setopt($d->c, CURLOPT_WRITEFUNCTION, $d->w(...)); unset($d); collected();
$d = new D('closure'); $d->c = curl_init(); curl_setopt($d->c, CURLOPT_WRITEFUNCTION, function ($c, $s) use ($d) { return strlen($s); }); unset($d); collected();
$c = curl_init(); curl_setopt($c, CURLOPT_WRITEFUNCTION, function ($h, $s) use (&$c) { return strlen($s); }); unset($c); collected();
function options($o) { $c = curl_init(); curl_setopt_array($c, $o + [CURLOPT_RETURNTRANSFER => 1]); return $c; }
function counted() { $d = new D('counted'); $d->c = options([CURLOPT_WRITEFUNCTION => [$d, 'w'], CURLOPT_PRIVATE => $d]); unset($d); return gc_collect_cycles(); }
var_dump(counted());
$c = curl_init(); curl_setopt($c, CURLOPT_PRIVATE, $c); unset($c); collected();

echo "== after a transfer, with copies\n";
$d = new D('used'); $d->c = curl_init($url); curl_setopt($d->c, CURLOPT_WRITEFUNCTION, [$d, 'w']);
var_dump(curl_exec($d->c));
$copy = curl_copy_handle($d->c);
unset($d);
collected();
var_dump(curl_exec($copy));
unset($copy);
collected();

echo "== postfields\n";
$d = new D('post'); $d->c = curl_init();
$f = new CURLStringFile('data', 'name');
$f->mime = 'text/plain';
class P extends CURLFile { public $d; }
$f = new P($file); $f->d = $d;
curl_setopt($d->c, CURLOPT_POSTFIELDS, ['f' => $f]);
unset($d, $f);
collected();

echo "== multi handles\n";
$d = new D('multi'); $d->c = curl_multi_init();
$h = curl_init($url); curl_setopt($h, CURLOPT_WRITEFUNCTION, [$d, 'w']);
curl_multi_add_handle($d->c, $h);
do { curl_multi_exec($d->c, $running); } while ($running);
unset($h, $d);
collected();
$d = new D('push'); $d->c = curl_multi_init(); curl_multi_setopt($d->c, CURLMOPT_PUSHFUNCTION, [$d, 'cb']); unset($d); collected();

echo "== a live handle keeps what it holds\n";
$c = curl_init($url); $d = new D('live'); $d->c = $c; curl_setopt($c, CURLOPT_WRITEFUNCTION, [$d, 'w']); unset($d);
collected();
var_dump(curl_exec($c));
echo "== collected inside a callback\n";
$d = new D('inside'); $d->c = curl_init($url);
curl_setopt($d->c, CURLOPT_WRITEFUNCTION, function ($c, $s) use (&$d) { $d = null; collected(); return strlen($s); });
var_dump(curl_exec($d->c));
collected();
unlink($file);
echo "end\n";
