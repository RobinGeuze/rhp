<?php
// Element and property writes and unsets release what they drop, nested in
// whatever holds it, before the next instruction, and nothing else.
class D
{
    public $x;
    public function __construct(public string $n, $x = null) { $this->x = $x; }
    public function __destruct() { echo "[$this->n]"; }
    public function me() { return $this; }
}
class P
{
    public $u; public ?D $t = null; public array $a = []; public ?P $p = null;
    public int|string|null|D $s = null;
    public static $su; public static ?D $st = null; public static array $sa = [];
}
class Magic
{
    private array $d = [];
    public function __get($n) { return $this->d[$n] ?? null; }
    public function __set($n, $v) { $this->d[$n] = $v; }
    public function __unset($n) { unset($this->d[$n]); }
}
class RefMagic
{
    public array $d = [];
    public function &__get($n) { if (!isset($this->d[$n])) { $this->d[$n] = null; } return $this->d[$n]; }
}
class Made { public function __get($n) { return [new D("made for $n")]; } }
class AA implements ArrayAccess
{
    public array $d = [];
    public function offsetGet($o): mixed { return $this->d[$o] ?? null; }
    public function offsetSet($o, $v): void { if ($o === null) { $this->d[] = $v; } else { $this->d[$o] = $v; } }
    public function offsetExists($o): bool { return isset($this->d[$o]); }
    public function offsetUnset($o): void { unset($this->d[$o]); }
}
function line(string $s) { echo " $s\n"; }

function cases(string $title): void
{
    echo "== $title\n";
    // Elements: every depth, every kind of key.
    $k = 'k'; $i = 0;
    $a = [new D('e0'), 'k' => new D('ek')]; $a[$i] = 1; line('int key'); $a[$k] = new D('ek2'); line('string key'); unset($a[$k]); line('unset');
    $a = ['k' => ['j' => [new D('n1'), new D('n2')]]]; $a['k']['j'][0] = null; line('nested'); unset($a['k']['j'][1]); line('nested unset');
    $a = [[new D('m1'), new D('m2')]]; $a[0] = 0; line('an array of them');
    $a = [new D('same')]; $d = $a[0]; $a[0] = 1; line('still held'); $d = 1; line('gone');
    $a = [new D('self')]; $a[0] = $a[0]; line('itself'); $a[0] = [$a[0]]; line('wrapped'); $a[0] = $a[0][0]; line('unwrapped'); $a = 0; line('gone');
    // A shared array is copied: the other copy holds on.
    $a = [new D('cow')]; $b = $a; $a[0] = 1; line('one copy written'); unset($b[0]); line('the other');
    // Elements that are references.
    $a = [new D('ref')]; $r = &$a[0]; $a[0] = 1; line('written through'); unset($r);
    $a = [new D('ref unset')]; $r = &$a[0]; unset($a[0]); line('alias left'); $r = 1; line('alias written'); unset($r);
    $a = [new D('rebound')]; $v = 5; $a[0] = &$v; line('element rebound'); unset($v, $a);
    // Results and compound writes.
    $a = [null]; $x = $a[0] = new D('result'); $a[0] = 1; line('the result holds it'); $x = 0; line('gone');
    $a = [null]; $a[0] ??= new D('coalesce'); $a[0] ??= new D('unused'); line('??='); $a[0] = 1; line('gone');
    $a = [new D('swap 1'), new D('swap 2')]; [$a[0], $a[1]] = [$a[1], 3]; line('list'); $a = 0; line('gone');
    // Properties.
    $o = new P;
    $o->u = new D('u1'); $o->u = new D('u2'); line('untyped'); unset($o->u); line('unset'); $o->u = 1;
    $o->t = new D('t1'); $o->t = new D('t2'); line('typed'); $o->t = null; line('null');
    $o->s = new D('union'); $o->s = 1.0; line('converted value');
    $o->a = [new D('a0'), new D('a1')]; $o->a[0] = 2; line('element'); unset($o->a[1]); line('element unset');
    $o->a = ['k' => [new D('ak')]]; $o->a['k'][0] = 3; line('deeper'); $o->a['k'][] = new D('ak2'); $o->a = []; line('all');
    $o->p = new P; $o->p->u = new D('pu'); $o->p->u = 1; line('property of a property');
    $o->p->t = new D('pt'); unset($o->p->t); line('unset below'); $o->p->a[] = new D('pa'); $o->p = null; line('holder');
    $r = &$o->u; $o->u = new D('ref prop'); $o->u = 1; line('property reference'); unset($r);
    $r = &$o->t; $o->t = new D('typed ref'); $o->t = null; line('typed reference'); $r = new D('typed alias'); $r = null; line('through the alias'); unset($r);
    // Static properties.
    P::$su = new D('su'); P::$su = 1; line('static');
    P::$st = new D('st'); P::$st = null; line('typed static');
    P::$sa['k'][0] = new D('sa'); P::$sa['k'][0] = 1; line('static element'); P::$sa['k'][1] = new D('sa2'); unset(P::$sa['k']); line('static element unset');
    // By name.
    $n = 'vv'; $$n = new D('by name'); $$n = 1; line('by name'); $$n = [new D('by name elem')]; ${$n}[0] = 1; line('element by name');
    $$n = new D('by name unset'); unset($$n); line('unset by name');
    $GLOBALS['g'] = new D('global'); $GLOBALS['g'] = [new D('global elem')]; line('global'); $GLOBALS['g'][0] = 1; line('global element');
    $GLOBALS['g'] = new D('global unset'); unset($GLOBALS['g']); line('global unset');
    // Magic, ArrayAccess, ArrayObject.
    $m = new Magic; $m->q = new D('magic'); $m->q = 1; line('__set'); $m->q = new D('magic 2'); unset($m->q); line('__unset');
    $m = new RefMagic; $m->q[0] = new D('ref magic'); $m->q[0] = 1; line('&__get'); $m->q[0] = new D('ref magic 2'); unset($m->q[0]); line('&__get unset');
    $m = new AA; $m[0] = new D('aa'); $m[0] = 1; line('offsetSet'); $m[] = new D('aa2'); unset($m[1]); line('offsetUnset');
    $m[2] = new P; $m[2]->u = new D('aa prop'); $m[2]->u = 1; line('property of an offset');
    $m = new ArrayObject(['k' => [new D('ao')]]); $m['k'][0] = 1; line('ArrayObject element'); $m['k'] = new D('ao2'); unset($m['k']); line('ArrayObject unset');
    $m = @(new Made)->list[0]; line('read'); $m = null; line('then dropped');
    $m = new Made; @$m->tmp[1] = 5; line('a temporary array written');
    // What an earlier instruction released does not wait for a write.
    $o = new P; $o->u = 'z'; $a = [1];
    $f = (new D('bound'))->me(...); $f = 1; line('closure'); $o->u .= 'z'; $a[0] = 2; line('writes');
    $f = [(new D('bound in array'))->me(...)]; $f[0] = 1; line('closure element');
    $o->u = (new D('bound in prop'))->me(...); $o->u = 1; line('closure property');
}

cases('none alive');
$one = new D('one');
cases('one alive');
$live = [];
for ($i = 0; $i < 300; $i++) { $live[] = new class { function __destruct() { $GLOBALS['n']++; } }; }
$n = 0;
cases('300 alive');
for ($i = 0; $i < 300; $i += 2) { $live[$i] = null; if ($n !== $i / 2 + 1) { echo "late at $i\n"; } }
echo "$n\n";
for ($i = 1; $i < 300; $i += 2) { unset($live[$i]); if ($n !== 150 + ($i + 1) / 2) { echo "late at $i\n"; } }
echo "$n\n";

// Exceptions belong to the write.
class T { public function __destruct() { throw new Exception('thrown'); } }
$a = [new T]; $o = new P; $o->u = new T;
try { $a[0] = 1; echo "not here\n"; } catch (Exception $e) { echo $e->getMessage(), ' ', $a[0], "\n"; }
try { $o->u = 1; echo "not here\n"; } catch (Exception $e) { echo $e->getMessage(), ' ', $o->u, "\n"; }
$a = [new T];
try { unset($a[0]); echo "not here\n"; } catch (Exception $e) { echo $e->getMessage(), ' ', count($a), "\n"; }
echo "end\n";
