<?php
// A static property as the object of a write or unset is fetched for writing.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class C { static $s; static ?stdClass $u; static int $i; public $p; }
function t($f){ try { $f(); } catch (Throwable $e) { echo get_class($e),": ",$e->getMessage(),"\n"; } }
t(function(){ C::$s->p = 1; });
t(function(){ C::$u->p = 1; });
t(function(){ C::$u->p->q = 1; });
t(function(){ C::$u->p++; });
t(function(){ C::$u->p .= 'x'; });
t(function(){ $n='u'; C::$$n->p = 1; });
t(function(){ $n='C'; $n::$u->p = 1; });
t(function(){ C::$u->p[] = 1; });
t(function(){ $x = &C::$u->p; });
t(function(){ unset(C::$u->p); });
t(function(){ C::$u['a'] = 1; });
t(function(){ C::$i[0] = 1; });
