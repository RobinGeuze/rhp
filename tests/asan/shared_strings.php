<?php
// Builtins hold the strings they were given while user code (a __toString(),
// a callback, an error handler) replaces and frees the variables they came
// from; the reflection descriptors outlive the objects that show them.
class S {
    public function __construct(private Closure $f, private string $s) {}
    public function __toString(): string { ($this->f)(); return $this->s; }
}
function big(string $s): string { return str_repeat($s, 500); }
$a = null;
$drop = function () use (&$a) { $a = null; $a = big('zz '); };
$fail = [];
$check = function (string $name, $want, $got) use (&$fail) { if ($want !== $got) { $fail[] = $name; } };
for ($i = 0; $i < 200; $i++) {
    $s = big('abc ');
    $a = big('abc ');
    $list = [&$a, new S($drop, 'x'), &$a];
    $check('implode', $s . '-x-' . big('zz '), implode('-', $list));
    $a = big('abc ');
    $check('sprintf', $s . 'x', vsprintf('%s%s', [&$a, new S($drop, 'x')]));
    $a = big('abc ');
    $check('preg_replace_callback', strtoupper($s), preg_replace_callback('/\w+/u', function ($m) use ($drop) {
        $drop();
        preg_match('/(z)(z)/u', big('zz '), $n);
        return strtoupper($m[0]);
    }, $a));
    $a = big('abc ');
    preg_match_all('/(a)(b)(c)/u', $a, $a, PREG_SET_ORDER);
    $check('preg_match_all', 500, count($a));
    $a = big('abc ');
    $parts = [&$a, 'q'];
    $check('str_replace', [big('xbc '), 'q'], str_replace(['a', new S($drop, 'q')], ['x', new S($drop, 'q')], $parts));
    $a = big('abc ');
    $t = trim($a, 'x');
    $a[0] = '#';
    $t[1] = '%';
    $check('trim', ['#', '%'], [$a[0], $t[1]]);
    $a = big('abc ');
    set_error_handler(function () use ($drop) { $drop(); return true; });
    $check('ord', 97, ord($a));
    $a = big('abc ');
    $check('array to string', $s . 'Array' . big('zz '), implode('', [&$a, [1], &$a]));
    restore_error_handler();
    eval("class C$i extends ArrayObject { public ?int \$p = 1; public function m$i(self|int \$a = 1, string ...\$b): static {} }");
    $r = new ReflectionClass("C$i");
    $ms = $r->getMethods();
    $ps = $r->getMethod("m$i")->getParameters();
    $prop = $r->getProperties()[0];
    unset($r);
    $check('reflection', ["m$i", 'a', "C$i|int", 'p', 1], [$ms[0]->name, $ps[0]->name, (string) $ps[0]->getType(), $prop->name, $prop->getDefaultValue()]);
}
gc_collect_cycles();
echo $fail ? implode(', ', array_unique($fail)) : 'ok', "\n";
