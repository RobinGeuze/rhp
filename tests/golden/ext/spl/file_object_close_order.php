<?php
// When a SplFileObject's stream is flushed and closed.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
$t = sys_get_temp_dir() . '/w10f' . getmypid();
$f = new SplFileObject($t, 'w'); $f->fwrite('hello'); $r = $f; unset($f); echo filesize($t), "\n"; $r = null; clearstatcache(); echo file_get_contents($t), "\n";
class W2 { public $context; function stream_open($p, $m, $o, &$x) { return true; } function stream_write($d) { echo "w $d\n"; return strlen($d); } function stream_flush() { echo "flush\n"; return true; } function stream_close() { echo "close\n"; } function stream_stat() { return []; } function url_stat($p, $f) { return []; } function stream_eof() { return true; } }
stream_wrapper_register('w2', 'W2');
$f = new SplFileObject('w2://x', 'w'); $f->fwrite('a'); unset($f); echo "--\n";
$f = new SplFileObject('w2://x', 'w'); $f->fwrite('b'); $g = new stdClass; $g->f = $f; $g->g = $g; unset($f, $g); gc_collect_cycles(); echo "--\n";
unlink($t); $f = new SplFileObject('w2://x', 'w'); echo "end\n";
