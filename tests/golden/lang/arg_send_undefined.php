<?php
// An undefined variable sent to a callee known only at run time: warned about
// once, when it is sent and at that line, for a by-value parameter only; a
// callee that cannot be called fails before.
set_error_handler(function ($no, $msg, $file, $line) { echo "[$msg @$line]\n"; return true; });
class N {}
class A
{
    function v($a, $b = 0) { echo "v:", json_encode([$a, $b]), "\n"; }
    function r(&$a, $b = 0) { echo "r:", json_encode([$a, $b]), "\n"; $a = 'set'; }
    function mix($a, &$b, $c, &...$d) { $b = 'b'; foreach ($d as &$x) $x = 'd'; }
    static function sv($a, $b = 0) { echo "sv:", json_encode([$a, $b]), "\n"; }
    private function p($a) {}
    function __invoke($a, $b = 0) { echo "invoke\n"; }
}
class C { function __construct($a, &$b = null) { $b = 'made'; } }
class M { function __call($n, $a) { echo "$n:", json_encode($a), "\n"; } static function __callStatic($n, $a) { echo "$n:", json_encode($a), "\n"; } }
class P extends A { function go() { parent::v($undef, print("p\n")); parent::r($un2); var_dump($un2); static::sv($un3); self::r($un4); var_dump($un4); } }
class H { public $h { set { $this->h = $value; } } }
class H2 extends H { public $h { set { parent::$h::set($undef); } } }
enum E: int { case X = 1; }
function t($f) { try { $f(); } catch (\Throwable $e) { echo get_class($e), ": ", str_replace(__DIR__ . "/", "", $e->getMessage()), " @", $e->getLine(), "\n"; } }
t(function () { $o = new A; $o->v($undef, print("printed\n")); });
t(function () { $o = new A; $o->r($undef, print("printed\n")); var_dump($undef); });
t(function () { $o = new A; $e = []; $o->v($undef, $e[5]); });
t(function () { $o = new A; $o->v($undef, NOPE); });
t(function () { $o = new A; $o->v($undef, true); });
t(function () { $o = new A; $o->v($undef, $other); });
t(function () { $o = new A; $o->mix($a, $b, $c, $d, $e); var_dump(isset($a), $b, isset($c), $d, $e); });
t(function () { A::sv($undef, print("printed\n")); });
t(function () { $o = new A; $o->p($undef); });
t(function () { $o = new A; $o->nope($undef); });
t(function () { $o = null; $o->nope($undef); });
t(function () { new N($undef); });
t(function () { new N($undef, print("x\n")); });
t(function () { new C($undef, $made); var_dump($made); });
t(function () { new class($undef, $made) { function __construct($a, &$b) { $b = 'anon'; } }; });
t(function () { new Nope($undef); });
t(function () { $m = new M; $m->foo($undef, 1); M::bar($undef, print("b\n")); });
t(function () { (new P)->go(); });
t(function () { $h = new H2; $h->h = 1; });
t(function () { $f = 'nofn'; $f($undef); });
t(function () { $f = 'json_encode'; var_dump($f($undef)); });
t(function () { $f = 'sort'; $f($undef); });
t(function () { $f = 'preg_match'; $f('/a/', 'a', $m); echo json_encode($m), "\n"; });
t(function () { $f = 'A::sv'; $f($undef); });
t(function () { $f = ['A', 'sv']; $f($undef); });
t(function () { $f = [new A, 'r']; $f($undef); var_dump($undef); });
t(function () { $f = [new A, 'nope']; $f($undef); });
t(function () { $f = 'Nope::x'; $f($undef); });
t(function () { $f = 5; $f($undef); });
t(function () { E::tryFrom($undef, print("p\n")); });
t(function () { Nope::x($undef); });
t(function () { A::nope($undef); });
t(function () { $c = function ($a) {}; $c->call($undef); });
t(function () { $c = function (&$a) { $a = 5; }; $c->__invoke($undef); var_dump($undef); });
t(function () { $c = function (&$a) { $a = 5; }; [$c, '__invoke']($undef); var_dump($undef); });
t(function () { $c = function ($a) {}; $c->nope($undef); });
t(function () { $c = function ($a) { var_dump($a); }; $c($undef); $c->__invoke($undef); });
t(function () { $g = (function () { var_dump(yield 1); })(); $g->current(); $g->send($undef); });
t(function () { $m = 'v'; $o = new A; $o->$m($undef, print("p\n")); $m = 'r'; $o->$m($u2, print("p\n")); var_dump($u2); });
t(function () { $m = 'sv'; A::$m($undef, print("p\n")); $m = 'nope'; A::$m($undef); });
t(function () { $o = new A; $o($undef, print("p\n")); });
t(function () {
    $o = new A;
    $o->v(
        $undef,
        $second
    );
});
// An earlier argument that a by-reference parameter refuses comes first.
function one() { return 1; }
t(function () { $o = new A; $o->mix(1, 2, $undef); });
t(function () { $o = new A; $o->mix(1, one(), $undef); });
t(function () { $f = [new A, 'mix']; $f(1, 2, $undef); });
t(function () { $c = function (&$a, $b) {}; $c(1, $undef); });
t(function () { $c = function (&$a, $b) {}; $c(one(), $undef); });
t(function () { $f = 'sort'; $f([1], $undef); });
t(function () { new C(1, 2, $undef); });
t(function () { A::sv(1, 2, $undef); });
// What is called is undefined itself.
t(function () { $f($undef); });
t(function () { $o->m($undef); });
t(function () { $o = new A; $o->$m($undef); });
t(function () { $c::m($undef); });
t(function () { $c::$m($undef); });
t(function () { A::$m($undef); });
t(function () { $c = 5; $c::m($undef); });
t(function () { $c = 5; $m = 'x'; $c::$m($undef); });
t(function () { new $c($undef); });
// A handler that throws: no later argument runs, nothing is called.
set_error_handler(function ($no, $msg, $file, $line) { throw new ErrorException($msg, 0, $no, $file, $line); });
t(function () { $o = new A; $o->v($undef, print("not printed\n")); });
t(function () { $o = new A; $o->mix($a, $b, $c); });
