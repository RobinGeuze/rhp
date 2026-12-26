<?php
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
$o=new stdClass; $o->a=new stdClass; function f(){global $o; echo "f\n"; $o->a = new stdClass; return 1;}
$o->a->x = f(); var_dump($o);
$o->z=5;
try { $o->z->x = f(); } catch (Error $e) { echo $e->getMessage(), "\n"; }
$l=[new stdClass]; function g(){global $l; echo "g\n"; $l=[new stdClass]; return 1;}
$l[0]->q=g(); var_dump($l);
$l[0]->q.=g(); var_dump($l);
try { $o->z->x ??= f(); } catch (Error $e) { echo $e->getMessage(), "\n"; }
class M{ private $d; function __get($n){ echo "get $n\n"; return $this->d??=new stdClass; } }
$m=new M; $m->k->y=f();
$m->k->y??=f();
$m->j->z??=f();
echo "-- fetched after the value\n";
class S { public $st; public $log = []; function swap() { $this->st = new S; return 5; } static $c;
  static function sw() { self::$c = [new S]; return 6; } }
$s = new S; $s->st = new S; $old = $s->st;
$s->st->st = $s->swap(); var_dump($old->st, $s->st->st);
$s->st->{'l' . 'og'} = $s->swap(); var_dump($s->st->log);
S::$c = [$old]; S::$c[0]->st = S::sw(); var_dump($old->st, S::$c[0]->st);
S::$c = [$old]; S::$c[0]->st ??= S::sw(); var_dump($old->st, S::$c[0]->st);
function k($k) { echo "key $k\n"; return $k; }
function v() { echo "value\n"; return 1; }
$q = ['a' => ['b' => new S]];
$q[k('a')][k('b')]->{k('st')} = v();
$q[k('a')][k('b')]->{k('log')} ??= v();
$q[k('a')][k('b')]->{k('new')} ??= v();
try { $q[k('a')][k('c')]->{k('new')} ??= v(); } catch (Error $e) { echo $e->getMessage(), "\n"; }
var_dump($q);
