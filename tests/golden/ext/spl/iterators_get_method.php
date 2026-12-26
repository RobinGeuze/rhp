<?php
// Method calls on objects whose parent constructor did not run, what the
// iterators forward to, and MultipleIterator's dimensions.
function t(string $n, callable $f): void {
    try { $r = $f(); echo "$n: ", json_encode($r), "\n"; }
    catch (Throwable $e) { echo "$n: ", $e::class, ': ', $e->getMessage(), "\n"; }
}
class R extends RecursiveIteratorIterator {
    function __construct(bool $init = false) {
        t('in the constructor', fn() => $this->own());
        if ($init) { parent::__construct(new RecursiveArrayIterator([1, [2]])); }
    }
    function own() { return 'own'; }
    static function st() { return 'static'; }
    function up() { return parent::getDepth(); }
}
class T extends RecursiveTreeIterator { function __construct() {} function own() { return 'own'; } }
class F extends SplFileObject { function __construct() {} function own() { return 'own'; } function up() { return parent::fgets(); } function up2() { return parent::getFlags(); } }
class G extends GlobIterator { function __construct() {} function own() { return 'own'; } }
foreach (['R', 'T', 'F', 'G'] as $c) {
    echo "== $c\n";
    $o = new $c;
    t('own', fn() => $o->own());
    t('dynamic', function () use ($o) { $m = 'own'; return $o->$m(); });
    t('spread', fn() => $o->own(...[]));
    t('unknown', fn() => $o->unknown());
    t('call_user_func', fn() => call_user_func([$o, 'own']));
    t('reflection', fn() => (new ReflectionMethod($o, 'own'))->invoke($o));
    t('is_callable', fn() => is_callable([$o, 'own']));
    t('valid', fn() => $o->valid());
    t('count', fn() => count($o));
}
t('static', fn() => (new R)->st());
t('F::up', fn() => (new ReflectionMethod('F', 'up'))->invoke(new F));
t('F::up2', fn() => (new ReflectionMethod('F', 'up2'))->invoke(new F));
t('F getFlags', fn() => call_user_func([new F, 'getFlags']));
$r = new R(true);
for ($i = 0; $i < 2; $i++) { t('initialized', fn() => [$r->own(), $r->up(), $r->getDepth()]); }

echo "== forwarded\n";
class Inner extends ArrayIterator { function hi($a, $b = 2) { return [$a, $b]; } private function priv() { return 1; } }
class Magic extends ArrayIterator { function __call($n, $a) { return [$n, $a]; } }
$i = new IteratorIterator(new Inner([1]));
t('hi', fn() => $i->hi(1));
t('named', fn() => $i->hi(b: 5, a: 4));
t('none', fn() => $i->none(1));
$l = new LimitIterator(new CachingIterator(new NoRewindIterator(new Inner([1]))));
t('deep', fn() => $l->hi(7));
t('deep none', fn() => $l->none());
t('caching', fn() => $l->hasNext());
t('magic', fn() => (new LimitIterator(new IteratorIterator(new Magic([1]))))->foo(1, 2));
t('rii', fn() => (new RecursiveIteratorIterator(new RecursiveArrayIterator([1])))->getArrayCopy());
t('rii none', fn() => (new RecursiveIteratorIterator(new RecursiveArrayIterator([1])))->none());

echo "== MultipleIterator\n";
$a = new ArrayIterator([1, 2]); $b = new ArrayIterator([3, 4]);
foreach ([0, 1, 2] as $flags) {
echo "-- flags $flags\n";
$m = new MultipleIterator($flags);
t('write', function () use ($m, $a, $b) { $m[$a] = 'a'; $m[$b] = null; });
t('count', fn() => [$m->countIterators(), $m->containsIterator($b)]);
t('read', fn() => [$m[$a], $m[$b]]);
t('read none', fn() => $m[new ArrayIterator([])]);
t('coalesce', fn() => [$m[new ArrayIterator([])] ?? 'no', $m[$b] ?? 'null', $m[$a] ?? 'no']);
t('isset', fn() => [isset($m[$a]), isset($m[$b]), isset($m[new stdClass]), empty($m[$a]), empty($m[$b])]);
t('write again', function () use ($m, $b) { $m[$b] = 'a'; });
foreach ($m as $k => $v) { echo json_encode([$k, $v]), "\n"; }
unset($m[$b]);
unset($m[new stdClass]);
t('unset', fn() => $m->countIterators());
t('not an iterator', function () use ($m) { $m[new stdClass] = 1; });
t('aggregate', function () use ($m) { $m[new ArrayObject] = 1; });
t('append', function () use ($m) { $m[] = 1; });
t('string', function () use ($m) { $m['x'] = 1; });
t('string read', fn() => $m['x']);
t('string isset', fn() => isset($m['x']));
t('string unset', function () use ($m) { unset($m['x']); });
t('closure', function () use ($m) { $m[fn() => 1] = 1; });
t('nested', function () use ($m, $a) { $m[$a] = [1]; @$m[$a][] = 2; return $m[$a]; });
t('compound', function () use ($m, $a) { $m[$a] = 'x'; $m[$a] .= 'y'; return $m[$a]; });
}
class MA extends MultipleIterator implements ArrayAccess {
    function offsetExists($o): bool { echo "exists\n"; return true; }
    function offsetGet($o): mixed { echo "get\n"; return 'got'; }
    function offsetSet($o, $v): void { echo "set\n"; }
    function offsetUnset($o): void { echo "unset\n"; }
}
$n = new MA(0);
$n['x'] = 1; $n[] = 1; $n[$a] = 'i';
t('sub', fn() => [$n['x'], $n['x'] ?? 'no', isset($n['x']), empty($n['x']), $n[$a], isset($n[$a])]);
unset($n['x'], $n[$a]);
t('sub count', fn() => $n->countIterators());
$n[$a] = 1; $c = clone $n; unset($n[$a]);
t('clone', fn() => [$n->countIterators(), $c->countIterators()]);

echo "== closed generators\n";
function g() { yield 1; }
$g = g(); foreach ($g as $_);
foreach (['IteratorIterator', 'NoRewindIterator', 'LimitIterator', 'CachingIterator'] as $c) { t($c, fn() => new $c($g) instanceof $c); }
$ap = new AppendIterator; $ap->append(g());
t('append', fn() => iterator_to_array($ap));
t('append again', fn() => iterator_to_array($ap));
t('append closed', function () use ($g) { $x = new AppendIterator; $x->append($g); });
