<?php
ob_start(fn($out) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $out));
class P { public int $d = 1; function __get($name) { echo "get $name\n"; return 5; } }
class C extends P { public int $d = 2 { get => parent::$d::get(); } }
class CN extends P { public int $d { get => parent::$d::get(); } }
class G1 extends C { public int $d { get => parent::$d::get(); } }
class G2 extends CN { public int $d { get => parent::$d::get(); } }
class G3 extends C { public int $d { get => 1+$this->d; } }
class G4 extends C { public int $d { get => 5; } }
class G5 extends C { public int $d { set => $value; } }
class G6 extends C { public int $d; }
class G7 extends CN { public int $d; }
class G8 extends G1 { }
class G9 extends G1 { public int $d = 3 { get => parent::$d::get(); } }
class GA extends G3 { public int $d; }
class GB extends CN { public int $d { get => 1+$this->d; } }
class Q { public int $d = 1 { get => 1+$this->d; } function __get($name) { echo "get $name\n"; return 5; } }
class R extends Q { public int $d { get => 1+$this->d; } }
class S extends Q { public int $d; }
class T extends Q { public int $d { get => 4; } }
class U extends T { public int $d { get => parent::$d::get(); } }
foreach (['C','CN','G1','G2','G3','G4','G5','G6','G7','G8','G9','GA','GB','R','S','T','U'] as $c) { echo "$c: "; try { var_dump((new $c)->d); } catch (Error $e) { echo $e->getMessage(), "\n"; }
 $o=new $c; try { $o->d=7; var_dump($o->d); } catch (Error $e) { echo $e->getMessage(), "\n"; }  var_dump($o); }
class PP { public int $d = 1; public $u; function __get($n) { throw new Exception("get"); } }
class AA extends PP { public int $d = 2 { get { return parent::$d::get(3); } set { parent::$d::set("x"); } }
  public $u { get { unset($this->q); return parent::$u::get(); } set { parent::$u::set(); } } public $q; }
$a = new AA; foreach ([fn()=>$a->d, fn()=>$a->d="5", fn()=>$a->u=1, fn()=>$a->u] as $f) try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), $e->getMessage(), "\n", $e->getTraceAsString(), "\n"; }
class BB extends PP { public int $d = 2 { get { return parent::$d::get(); } set { debug_print_backtrace(); parent::$d::set($value); } } }
$b = new BB; $b->d = 4; var_dump($b->d);
class S { public function __toString(): string { debug_print_backtrace(); return "s"; } }
class Q { public string $s = ''; } class R extends Q { public string $s = '' { set(string|S $v) { parent::$s::set($v); } } }
$r = new R; $r->s = new S; var_dump($r->s);
