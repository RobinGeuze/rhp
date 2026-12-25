<?php
// An error handler that takes the object away while it reports the creation of a
// dynamic property: nothing is created, the object is destructed at once, and
// an Error follows.
class D { public $n = 0; function __destruct() { echo "~D{$this->n} "; } }
function run($name, $f) { echo "$name: "; try { $f(); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(); } $e = $f = null; echo " ["; $z = []; for ($i = 0; $i < 5; $i++) { $z[] = $q = new stdClass; echo spl_object_id($q), " "; } echo "]\n"; $q = null; $z = array_reverse($z); while ($z) array_pop($z); }
$h = function ($n, $m) { global $o, $mode; echo "[$m] "; if ($mode === 'null') $o = null; elseif ($mode === 'other') $o = new stdClass; elseif ($mode === 'arr') $o = [1]; elseif ($mode === 'throw') throw new Exception('t'); return true; };
set_error_handler($h);
foreach (['null', 'other', 'arr', 'throw', 'none'] as $mode) {
  echo "== $mode\n";
  run('assign', function () { global $o; $o = new D; $r = $o->x = 1; var_dump($r); var_dump($o); });
  run('assign tmp', function () { global $o; $o = new D; $r = $o->x = new D; $r = null; echo gettype($o); });
  run('op', function () { global $o; $o = new D; $r = $o->x .= 'a'; var_dump($r); var_dump($o); });
  run('op??', function () { global $o; $o = new D; $r = $o->x ??= 'a'; var_dump($r); var_dump($o); });
  run('inc', function () { global $o; $o = new D; $r = $o->x++; var_dump($r); var_dump($o); });
  run('preinc', function () { global $o; $o = new D; $r = ++$o->x; var_dump($r); var_dump($o); });
  run('dim', function () { global $o; $o = new D; $r = $o->x[] = 3; var_dump($r); var_dump($o); });
  run('dim2', function () { global $o; $o = new D; $r = $o->x['a']['b'] = 3; var_dump($r); var_dump($o); });
  run('ref', function () { global $o; $o = new D; $r = &$o->x; $r = 5; var_dump($o); });
  run('ref2', function () { global $o; $o = new D; $z = 4; $o->x = &$z; var_dump($o); });
  run('dyn', function () { global $o; $o = new D; $p = 'x' . 1; $o->$p = [1]; var_dump($o); });
  run('fn', function () { global $o; $o = new D; (function (&$q) { $q = 3; })($o->x); var_dump($o); });
  run('foreach', function () { global $o; $o = new D; foreach ([1, 2] as $o->x) { echo gettype($o), ' '; } var_dump($o); });
  run('list', function () { global $o; $o = new D; [$o->x, $o->y] = [1, 2]; var_dump($o); });
}
