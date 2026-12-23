<?php
// php asks per method whether a subclass overrides it: every operation on
// `$a[$i]` runs the user's method only when that one is overridden.
set_error_handler(function ($n, $m) { echo "  [$n] $m\n"; return true; });
trait Says { private function say(string $m, ...$a): void { echo "  $m(", implode(', ', array_map(fn($v) => var_export($v, true), $a)), ")\n"; } }
class G extends SplFixedArray { use Says; public function offsetGet($i): mixed { $this->say('get', $i); return is_int($i) ? parent::offsetGet($i) : 'odd'; } }
class S extends SplFixedArray { use Says; public function offsetSet($i, $v): void { $this->say('set', $i, $v); if ($i !== null) { parent::offsetSet($i, $v); } } }
class E extends SplFixedArray { use Says; public function offsetExists($i): bool { $this->say('exists', $i); return true; } }
class U extends SplFixedArray { use Says; public function offsetUnset($i): void { $this->say('unset', $i); parent::offsetUnset($i); } }
class C extends SplFixedArray { use Says; public function count(): int { $this->say('count'); return 42; } }
class I extends SplFixedArray { use Says; public function getIterator(): Iterator { $this->say('iterator'); return new ArrayIterator(['x']); } }
class T extends SplFixedArray { use Says; public function toArray(): array { $this->say('toArray'); return ['t']; } }
class Z extends SplFixedArray { use Says; public function getSize(): int { $this->say('getSize'); return 9; } public function setSize(int $n): true { $this->say('setSize', $n); return parent::setSize($n); } }
class R extends SplFixedArray { public $r = [1]; public function &offsetGet($i): mixed { return $this->r; } }
class GG extends G {}
trait OG { public function offsetGet($i): mixed { return "trait $i"; } }
class TG extends SplFixedArray { use OG; }

function show(string $what, callable $f): void {
    echo $what, ":\n";
    try { $r = $f(); echo '  = ', var_export($r, true), "\n"; } catch (Throwable $e) { echo '  ', get_class($e), ': ', $e->getMessage(), "\n"; }
}
foreach (['SplFixedArray', 'G', 'S', 'E', 'U', 'C', 'I', 'T', 'Z', 'GG', 'TG'] as $c) {
    echo "=== $c\n";
    $a = new $c(3);
    show('write', function () use ($a) { $a[0] = 5; $a['1'] = 0; return $a[0] = 6; });
    show('append', function () use ($a) { $a[] = 1; });
    show('read', fn() => [$a[0], $a[1], $a[2]]);
    show('read out of range', fn() => $a[3]);
    show('coalesce', fn() => [$a[0] ?? 'd', $a[2] ?? 'd', $a[7] ?? 'd']);
    show('isset', fn() => [isset($a[0]), isset($a[2]), isset($a[7]), isset($a[-1])]);
    show('empty', fn() => [empty($a[0]), empty($a[1]), empty($a[7])]);
    show('increment', function () use ($a) { $a[0]++; $a[0] .= 'z'; return $a[0]; });
    show('nested write', function () use ($a) { $a[0][] = 1; });
    show('unset', function () use ($a) { unset($a[0]); unset($a[9]); });
    show('nested unset', function () use ($a) { unset($a[0][1]); });
    show('nested isset', fn() => isset($a[0][1]));
    show('count', fn() => [count($a), $a->count(), $a->getSize(), iterator_count($a)]);
    show('foreach', function () use ($a) { $r = []; foreach ($a as $k => $v) { $r[$k] = $v; } return $r; });
    show('toArray', fn() => [$a->toArray(), json_encode($a), $a->setSize(1), (array) $a]);
    show('destructure', function () use ($a) { [$x] = $a; [0 => $y] = $a; return [$x, $y]; });
}
echo "=== by-reference offsetGet\n";
$r = new R(1);
$r[0][] = 2;
$x = &$r[0];
$x[] = 3;
var_dump($r->r, $r[0]);
echo "=== trace\n";
class Th extends SplFixedArray {
    public function offsetGet($i): mixed { throw new Exception('get'); }
    public function offsetSet($i, $v): void { throw new Exception('set'); }
    public function offsetExists($i): bool { throw new Exception('exists'); }
    public function offsetUnset($i): void { throw new Exception('unset'); }
    public function count(): int { throw new Exception('count'); }
}
$t = new Th(1);
foreach ([function () use ($t) { return $t[0]; }, function () use ($t) { $t[0] = 1; }, function () use ($t) { return isset($t[0]); },
    function () use ($t) { unset($t[0]); }, function () use ($t) { return count($t); }, function () use ($t) { return $t[0] ?? 1; }] as $f) {
    try { $f(); } catch (Exception $e) { echo $e->getMessage(), "\n", preg_replace('~/.*/~', '', $e->getTraceAsString()), "\n"; }
}
