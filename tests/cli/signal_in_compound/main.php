<?php
// An asynchronous handler that writes elements and releases objects, run
// between the steps of the program's own compound assignments.
class S { static $s = ['k' => 0]; static $n = 0; }
class D { static $c = 0; function __destruct() { $l = []; $l['q'][0] = 1; self::$c++; } }
$c = 0;
pcntl_async_signals(true);
pcntl_signal(SIGUSR1, function () { global $c; $l = []; $l['q'] = [1]; $l['q'][0]++; $l['d'] = new D; $c++; });
$pid = posix_getpid();
$p = proc_open(['sh', '-c', "i=0; while [ \$i -lt 4000 ]; do kill -USR1 $pid 2>/dev/null; i=\$((i+1)); done"], [], $pipes);
$a = ['k' => 0, 'n' => ['j' => 0]];
$o = new stdClass; $o->p = ['k' => 0]; $o->i = 0;
$i = 0;
do {
    for ($z = 0; $z < 2000; $z++) {
        $i++;
        $a['k'] += 1; $a['n']['j']++; $a['n']['j'] += 0;
        $o->p['k'] += 1; $o->i += 1; S::$s['k'] += 1; S::$n += 1;
    }
} while (proc_get_status($p)['running']);
var_dump($a === ['k' => $i, 'n' => ['j' => $i]], $o->p === ['k' => $i], $o->i === $i, S::$s === ['k' => $i], S::$n === $i, $c > 0, D::$c === $c);
