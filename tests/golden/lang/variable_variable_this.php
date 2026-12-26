<?php

// `$$n` with $n = 'this': what each kind of fetch does with $this
// (zend_fetch_this_var); isset($$n) looks in the symbol table only.
set_error_handler(function ($n, $m, $f, $l) { echo "[$l: $m]\n"; return true; });
class A {
    public $x = 3; public $l = ['k' => 1]; public $o;
    function read() {
        $n = 'this';
        var_dump($$n === $this, ($$n ?? 'none') === $this, isset($$n), empty($$n));
        var_dump(isset($$n->x), empty($$n->x), $$n->x ?? 'q', isset($$n->l['k']), isset($$n->l['z']), $$n?->x, isset($$n->nope->x));
    }
    function write() {
        $n = 'this';
        foreach ([
            function () use ($n) { unset($$n['a']); }, function () use ($n) { unset($$n->x); },
            function () use ($n) { unset($$n->l['k']); }, function () use ($n) { unset($$n->o->p); },
            function () use ($n) { unset($$n); },
            function () use ($n) { $$n->x = 5; }, function () use ($n) { $$n->o->p = 5; }, function () use ($n) { $$n['a'] = 1; },
            function () use ($n) { $$n = 1; }, function () use ($n) { $$n->x += 1; }, function () use ($n) { $$n->x++; },
            function () use ($n) { $$n->l[] = 1; }, function () use ($n) { $r = &$$n->x; }, function () use ($n) { $r = &$$n; },
            function () use ($n) { $$n->x ??= 9; }, function () use ($n) { $$n->nope ??= 9; },
            function () use ($n) { [$$n->x] = [7]; }, function () use ($n) { foreach ([8] as $$n->x); },
            function () use ($n) { echo $$n->x, ' '; }, function () use ($n) { global $$n; },
        ] as $i => $f) {
            try { $f(); echo "$i ok\n"; } catch (Error $e) { echo $i, ' ', $e->getMessage(), "\n"; }
        }
        var_dump($this);
    }
    static function none() { $n = 'this'; var_dump($$n ?? 'none', isset($$n->x)); var_dump($$n); }
}
(new A)->read(); (new A)->write(); A::none();
$n = 'this';
try { unset($$n['a']); echo "ok\n"; } catch (Error $e) { echo $e->getMessage(), "\n"; }
try { unset($$n->a); echo "ok\n"; } catch (Error $e) { echo $e->getMessage(), "\n"; }
// a variable that does not exist
$n = 'none';
try { $$n->p = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
var_dump(array_key_exists('none', get_defined_vars()));
$n = 'none2'; unset($$n->p); unset($$n->p->q); var_dump(array_key_exists('none2', get_defined_vars()));
$n = 'obj'; $obj = new stdClass; $$n->p = 1; $$n->q['r'] = 2; $c = $obj; unset($$n->p); var_dump($c);
