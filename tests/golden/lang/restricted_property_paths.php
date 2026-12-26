<?php
// Paths over properties of restricted writes that hold nothing.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
class I { public int $n = 1; public array $a = []; public ?I $i = null; }
class R { public readonly I $p; public private(set) I $q; public private(set) array $s; public readonly array $t; public I $plain;
  static function in() { $o = new self; try { $o->t['k'] += 1; } catch (Error $e) { echo $e->getMessage(), "\n"; } try { $o->t['k'] = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; } } }
class U { public readonly I $p; function __construct() { unset($this->p); } function __get($n) { echo "get $n\n"; return new I; } }
function k($k) { echo "[$k]"; return $k; }
foreach ([
 'prop' => fn ($o) => $o->p->n += 1, 'inc' => fn ($o) => $o->p->n++, 'pre' => fn ($o) => ++$o->q->n, 'cat' => fn ($o) => $o->q->n .= k('v'),
 'dim' => fn ($o) => $o->s['a'] += 1, 'dim2' => fn ($o) => $o->s['a']['b'] .= k('w'), 'dim++' => fn ($o) => $o->t['a']++, 'deep' => fn ($o) => $o->p->i->i->n -= 1,
 'deep2' => fn ($o) => $o->p->a[k('x')][k('y')] += k(2), 'undef' => fn ($o) => $o->p->a[$u] += 1, 'coalesce' => fn ($o) => $o->p->n ??= 4, 'coalesce2' => fn ($o) => $o->s['a'] ??= 4,
 'w' => fn ($o) => $o->p->n = 1, 'w2' => fn ($o) => $o->s['a']['b'] = k('w'), 'ref' => function ($o) { $x = &$o->p->n; }, 'plain' => fn ($o) => $o->plain->n += 1, 'plain2' => fn ($o) => $o->plain->a[k(1)][$u]++,
] as $n => $f) foreach ([R::class, U::class] as $c) { echo "$n $c: "; try { $f(new $c); echo "done\n"; } catch (Error $e) { echo get_class($e), ' ', $e->getMessage(), "\n"; } }
foreach ([U::class, R::class] as $c) { $o = new $c; unset($o->p->a["k"], $o->p->n, $o->p->i->n); echo "unset\n"; }
R::in();
