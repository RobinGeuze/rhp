<?php
// A failed unserialize() frees what it parsed first (the return value), then
// var_destroy() goes through the delayed calls and the values duplicate keys
// replaced, one at a time.
class C
{
    public $x;
    public $n;
    function __destruct() { echo "~C ", json_encode($this->n), "\n"; }
}
class W
{
    public $n;
    function __wakeup() { echo "wakeup $this->n\n"; if ($this->n === 't') throw new Exception('w'); }
    function __destruct() { echo "~W $this->n\n"; }
}
class T
{
    public $n;
    function __destruct() { echo "~T $this->n\n"; throw new Exception("T$this->n"); }
}
set_error_handler(function ($n, $m) { echo "[$m]\n"; return true; });

$c = fn($n) => 'O:1:"C":1:{s:1:"n";s:1:"' . $n . '";}';
$w = fn($n) => 'O:1:"W":1:{s:1:"n";s:1:"' . $n . '";}';
$t = fn($n) => 'O:1:"T":1:{s:1:"n";s:1:"' . $n . '";}';
foreach ([
    'nested property' => 'O:1:"C":2:{s:1:"n";s:1:"p";s:1:"x";' . $c('q'),
    'wakeup between' => 'a:3:{i:0;' . $c('1') . 'i:1;' . $w('2') . 'i:2;' . $c('3'),
    'duplicate key' => 'a:2:{i:0;' . $c('1') . 'i:0;' . $c('2') . '}',
    'duplicate key, failed' => 'a:2:{i:0;' . $c('1') . 'i:0;' . $c('2'),
    'duplicate property, failed' => 'O:1:"C":2:{s:1:"n";' . $c('0') . 's:1:"n";i:5;',
    'two wakeups' => 'a:2:{i:0;' . $w('1') . 'i:1;' . $w('2'),
    'throwing wakeup' => 'a:3:{i:0;' . $w('t') . 'i:1;' . $w('u') . 'i:2;' . $c('3') . '}',
    'throwing destructors' => 'a:3:{i:0;' . $t('1') . 'i:1;' . $t('2') . 'i:2;' . $w('3'),
] as $name => $s) {
    echo "== $name\n";
    try {
        $r = unserialize($s);
        echo gettype($r), "\n";
        unset($r);
    } catch (Exception $e) {
        for (; $e; $e = $e->getPrevious()) echo 'caught ', $e->getMessage(), "\n";
    }
}
