<?php
// When objects go: library.
class D implements JsonSerializable { public $a=[]; public $p; function __construct(public $n, ...$h){ $this->p=$h; } function __destruct(){echo "~{$this->n}\n";} function __toString(){return "$this->n";} function jsonSerialize(): mixed { return $this->n[0] === 'j' ? new D('o'.$this->n) : ($this->n[0] === 'a' ? [new D('x'), 'k'=>new D('y')] : $this->n); } 
 function __serialize(): array { echo "ser\n"; return [new D2('sd')]; } function __unserialize($a): void { echo "unser\n"; $this->n = 'un'; } }
class D2 { function __construct(public $n){} function __destruct(){echo "~{$this->n}\n";} function __sleep() { return ['n']; } function __wakeup() { echo "wake\n"; } function __clone() { $this->n .= 'c'; } static function __set_state($a) { return new self('ss'); } }
function d($n, ...$h){ return new D($n, ...$h); }
function e($n){ return new D2($n); }
function t($n){ echo "-- $n\n"; }
t(1); echo json_encode(d('j1')), "\n"; echo json_encode([d('j2'), d('a3'), d('q')]), "\n";
t(2); $s = serialize(d('s')); echo $s, "\n"; $u = unserialize($s); $u = null; $s = serialize([e('p'), e('q')]); $u = unserialize($s); $u = null;
t(3); var_dump(e('vd')); print_r(e('pr')); var_export(e('ve')); echo "\n";
t(4); $x = clone e('cl'); $x = null; $x = clone(e('cw'), ['n' => 'new']); $x = null;
t(5); $r = new ReflectionProperty('D2', 'n'); echo $r->getValue(e('rp')), "\n"; $r->setValue($q = e('rs'), 'set'); $q = null; $r = new ReflectionClass('D2'); $i = $r->newInstanceArgs([d('na')]); $i = null; $i = $r->newInstanceWithoutConstructor(); $i->n = 'wc'; $i = null;
t(6); $l = $r->newLazyGhost(function($o) { echo "init\n"; $o->__construct('lz'); }); echo $l->n, "\n"; $l = null; $l = $r->newLazyProxy(fn($o) => e('px')); echo $l->n, "\n"; $l = null; $l = $r->newLazyGhost(function($o) {}); $l = null; echo "no\n";
t(7); ob_start(function($b) { return strtoupper($b); }); echo "x"; $z = e('ob'); $z = null; ob_end_flush(); echo "\n";
t(8); $a = [e('m1'), e('m2')]; $b = array_merge($a, [e('m3')]); $a = null; echo "a\n"; $b = array_slice($b, 1); echo "b\n"; $b = array_reverse($b); [$b0] = $b; $b = null; echo "c\n"; $b0 = null;
t(9); $k = array_combine(['a','b'], [e('c1'), e('c2')]); $k = array_diff_key($k, ['a'=>1]); echo "d\n"; $k = array_fill(0, 3, e('fl')); array_shift($k); $k = []; echo "e\n"; $k = array_column([['x'=>e('col')]], 'x'); $k = null;
t(10); class G implements ArrayAccess { public $d=[]; function offsetExists($o):bool{return isset($this->d[$o]);} function offsetGet($o):mixed{return $this->d[$o];} function offsetSet($o,$v):void{ if ($o===null) $this->d[]=$v; else $this->d[$o]=$v;} function offsetUnset($o):void{unset($this->d[$o]);} function __destruct(){echo "~G\n";} }
$g = new G; $g[] = e('g0'); $g['k'] = e('gk'); $g['k'] = e('gk2'); unset($g[0]); $x = $g['k'] ?? null; $g = null; echo "g\n"; $x = null;
t(11); abstract class Sg { private static ?D2 $i = null; static function get() { return self::$i ??= new D2('sing'); } static function reset() { self::$i = null; } } Sg::get(); Sg::get()->n; Sg::reset(); echo "rs\n";
t(12); function rec($n) { $l = e("rec$n"); if ($n) rec($n-1); return $l; } rec(2); echo "r\n"; $x = rec(1); echo "k\n"; $x = null;
t(13); try { (function() { $x = e('t1'); try { $y = e('t2'); throw new Exception(e('t3')->n); } finally { echo "fi\n"; } })(); } catch (Exception $ex) { echo $ex->getMessage(), "\n"; } unset($ex);
t(14); $str = sprintf('%s-%s', d('f1'), d('f2')); echo $str, "\n"; printf("%s\n", d('f3')); echo str_replace(['a'], [d('zz')], 'cab'), "\n"; echo max([1, 2]), implode(' ', array_map('strval', [d('sv')])), "\n";
t(15); goto end; end: $x = [e('g1'), 'n' => ['m' => e('g2')]]; array_walk_recursive($x, function($v) { echo get_class($v), "\n"; }); $x = null; $GLOBALS['zz'] = e('glob'); unset($GLOBALS['zz']); 
t(16); $x = e('l1'); $y = e('l2'); function st() { static $a = null; $a ??= e('static'); } st(); register_shutdown_function(function() use ($x) { echo "sd\n"; });
