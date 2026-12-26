<?php
// unset() through a variable or superglobal that does not exist warns and creates nothing.
set_error_handler(function ($n, $m) { echo "  [$m]\n"; return true; });
function has($n) { echo array_key_exists($n, $GLOBALS) ? "  $n exists\n" : "  $n absent\n"; }
function f() {
    unset($_SESSION['a']['b']); echo "1\n"; unset($_SESSION['a']); echo "2\n";
    unset($_SESSION['a']['b']['c']); echo "3\n"; unset($_SESSION->a); echo "4\n"; unset($_SESSION->a->b); echo "5\n"; unset($_SESSION['a']->b); echo "6\n"; has('_SESSION');
}
f(); unset($_POST); 
function g() { unset($_POST['q']); unset($_POST['q']['r']); has('_POST'); }
g();
function h() { $n = 'nope'; unset($$n['a']); unset($$n['a']['b']); unset($$n->a->b); unset($$n->a); var_dump(array_keys(get_defined_vars())); unset($$n); unset($GLOBALS['zz']['a']); unset($GLOBALS['zz']['a']['b']); unset($GLOBALS['zz']->a); unset($GLOBALS['zz']->a->b); unset($GLOBALS['zz']); has('zz'); unset($u['a']); unset($u['a']['b']); unset($u->a); unset($u->a->b); var_dump(array_keys(get_defined_vars())); }
h();
$n = '_SESSION'; unset($$n['x']['y']); has('_SESSION'); $n = 'nn'; unset($$n['x']['y']); has('nn'); unset($$n->x->y); has('nn');
unset($gg['a']['b']); has('gg'); unset($_SESSION['a']['b']); unset($GLOBALS['yy']['b']['c']); has('yy');
$_SESSION = ['k' => 1, 'a' => ['b' => 1, 'c' => 2]]; f(); print_r($_SESSION);
