<?php
// The destructor of a SplFileObject closes its file, whoever still holds it.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class L { function __construct(public $f) {} function __destruct() { echo __METHOD__, "\n"; try { var_dump($this->f->fwrite("abc")); } catch (Error $e) { echo $e->getMessage(), "\n"; } $o = $this->f; try { echo $o->getFilename(), "\n"; var_dump($o->eof()); } catch (Error $e) { echo $e->getMessage(), "\n"; } } }
class K { public $f; function __construct() { $this->f = new SplFileObject('php://memory', 'w+'); } function __destruct() { echo __METHOD__, "\n"; var_dump($this->f->fwrite("abc")); } }
class F extends SplFileObject { function __destruct() { echo __METHOD__, "\n"; $this->fwrite('x'); $GLOBALS['kept'] = $this; } }
$k = new K; $k->me = $k;
$l = new L(new SplTempFileObject); $l->me = $l; 
$f = new F('php://memory', 'w+'); unset($f); try { $kept->fwrite('y'); } catch (Error $e) { echo $e->getMessage(), "\n"; }
var_dump($kept);
$c = new SplFileObject('php://memory', 'w+'); $c2 = new stdClass; $c2->f = $c; $c2->me = $c2; unset($c, $c2); var_dump(gc_collect_cycles());
debug_zval_dump(new SplFileObject('php://memory', 'w+'));
stream_wrapper_register('w2', 'W2');
$f = new SplFileObject('w2://x', 'w'); $f->fwrite('a'); unset($f); echo "--\n";
$f = new SplFileObject('w2://x', 'w'); $f->fwrite('b'); $g = new stdClass; $g->f = $f; $g->g = $g; unset($f, $g); gc_collect_cycles(); echo "--\n";
unlink($t); $f = new SplFileObject('w2://x', 'w'); echo "end\n";
