<?php
// The last doc comment waits for the next declaration that takes one.
function d($r) { echo json_encode($r->getDocComment()), "\n"; }
/** @group one */
$x = 1;
class A {}
/** @group two */
require_once __DIR__ . '/doc_comments_kept.inc';
class B {
    /** m */
    public $p;
    function f() {}
    /** s */
    const X = 1;
    use T;
    function g() {}
}
trait T {}
/** @g three */
if (1) { class C {} }
/** fdoc */
define('Q', 1);
function ff() {}
/** dropped by the brace */
if (1) { }
function none() {}
foreach (['A', 'B', 'C'] as $c) d(new ReflectionClass($c));
d(new ReflectionFunction('ff')); d(new ReflectionFunction('none'));
d(new ReflectionMethod('B', 'f')); d(new ReflectionMethod('B', 'g')); d(new ReflectionClassConstant('B', 'X'));

echo "anonymous classes\n";
/** @template T of int */
$x = new class {};
d(new ReflectionClass($x));
/** first */
$y = 1;
$z = new class {};
d(new ReflectionClass($z));
/** b */
function f() { return new class {}; }
d(new ReflectionClass(f())); d(new ReflectionFunction('f'));
$a = new /** before class */ class /** after class */ (function () {}, 1) {};
d(new ReflectionClass($a));
$a = new class /** args */ (1) /** late */ {};
d(new ReflectionClass($a));
/** taken by the closure */
$a = new class (function /** in it */ () {}) {};
d(new ReflectionClass($a));

echo "closures\n";
/** g */
$g = function () {};
d(new ReflectionFunction($g));
/** h */
$h = 1; class H { public $a; }
d(new ReflectionClass('H'));
/** arrow */
$k = [1, fn() => 1, fn() => 2, static fn() => 3];
foreach ([1, 2, 3] as $i) d(new ReflectionFunction($k[$i]));
/** outer */
$n = fn() => fn /** inner */ () => 1;
d(new ReflectionFunction($n)); d(new ReflectionFunction($n()));
/** passed */
d(new ReflectionFunction(function (/** param */ $a, $b = 1 /** after */) {}));
$c = /** one */ $c2 = /** two */ static function & /** three */ () { static $x; return $x; };
d(new ReflectionFunction($c));

echo "names\n";
function /** before name */ n1 /** after name */ ($a) {}
class N2 /** cls */ { }
class /** early */ N3 extends N2 /** late */ implements Countable { function /** cnt */ count /** no */ (): int { return 0; } }
trait /** tr */ N4 /** tr2 */ { public $q; }
interface N5 /** if */ { const /** c1 */ A = 1 /** c2 */, B = 2, /** c3 */ C = 3; function a(); /** ab */ function b(); function c(); }
enum N6: string /** en */ { /** c */ case /** later */ A = 'a'; case B = 'b'; case C = 'c'; }
d(new ReflectionFunction('n1')); foreach (['N2', 'N3', 'N4', 'N5', 'N6'] as $c) d(new ReflectionClass($c));
d(new ReflectionMethod('N3', 'count')); d(new ReflectionProperty('N4', 'q'));
foreach (['A', 'B', 'C'] as $c) { d(new ReflectionClassConstant('N5', $c)); d(new ReflectionClassConstant('N6', $c)); }
foreach (['a', 'b', 'c'] as $m) d(new ReflectionMethod('N5', $m));

echo "members\n";
class M {
    /** p1 */
    public $a, $b = [1, 2], /** p3 */ $c = 1 + 2, $d /** p4 */ = 4;
    /** ph */
    public int $h { /** get */ get => 1; /** set */ final set(int /** v */ $v) { $f = function () {}; } }
    public int $i { get => (function () { return 1; })(); /** seti */ set { } }
    /** attr */
    #[Foo(/** in attr */ 1)]
    protected function m() { }
    #[Foo] /** attr2 */ #[Bar]
    function class /** semi */ () { }
    /** ctor */
    function __construct(/** x */ public $x = 5, private $y /** y */ = [1], /** z */ protected int $z = 0 { get => 1; }, $w = null) {}
    /** abs */
    const FUNCTION = 1, CLASS_ = self::FUNCTION;
    /** str */
    public $s = "a}b";
}
foreach ((new ReflectionClass('M'))->getProperties() as $p) {
    echo $p->name, ' '; d($p);
    foreach ($p->getHooks() as $h) { echo $h->name, ' '; d($h); }
}
foreach ((new ReflectionClass('M'))->getMethods() as $p) { echo $p->name, ' '; d($p); }
foreach ((new ReflectionClass('M'))->getReflectionConstants() as $p) { echo $p->name, ' '; d($p); }

echo "strings\n";
$x = (object) ["a" => 1]; $k = [1];
/** kept */ $s = "$x->a [$k[0]] {$k[0]}";
function s1() {}
/** kept */ $s = "$k[0]" . <<<X
  a $k[0]
  X;
function s2() {}
/** kept */ ?> text <?php function s3() {}
/** a **/ /* b */ /**/ # c
$s = strlen(...); if ($s) :
function s4() {} endif;
d(new ReflectionFunction('s1')); d(new ReflectionFunction('s2')); d(new ReflectionFunction('s3')); d(new ReflectionFunction('s4'));

echo "eval\n";
/** outside */
eval('function e1() {} /** in eval */ class E1 {} /** left */');
class After {}
d(new ReflectionFunction('e1')); d(new ReflectionClass('E1')); d(new ReflectionClass('After'));
eval('namespace Foo\\X; /** kept */ use A; const Q = 1; function e2() {} /** ns */ namespace Foo; class E {} /** last */ namespace Bar; class F {}');
eval('/** gone */ namespace { class G {} } namespace Baz { /** baz */ namespace\\X::class; class H {} }');
foreach (['Foo\\E', 'Bar\\F', 'G', 'Baz\\H'] as $c) d(new ReflectionClass($c));
d(new ReflectionFunction('Foo\\X\\e2'));
