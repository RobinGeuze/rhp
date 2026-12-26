<?php

// cases(), from() and tryFrom() through a case instead of the enum's name.

enum E: string
{
    case A = 'a';
    case B = 'b';

    public static function own()
    {
        return 1;
    }

    public function self()
    {
        return count($this->cases());
    }

    public function __call($n, $a)
    {
        return "call $n";
    }
}
enum U
{
    case A;
}

$e = E::A;
$u = U::A;
$m = 'cases';
$calls = [
    'cases' => fn () => count($e->cases()),
    'dynamic' => fn () => count($e->$m()),
    'unpacked' => fn () => count($e->$m(...[])),
    'from' => fn () => $e->from('b'),
    'named' => fn () => $e->from(value: 'b'),
    'named wrong' => fn () => $e->from(val: 'b'),
    'from none' => fn () => $e->from('q'),
    'tryFrom' => fn () => $e->tryFrom('q'),
    'case' => fn () => count($e->CASES()),
    'own' => fn () => $e->own(),
    'self' => fn () => $e->self(),
    'array' => fn () => count([$e, 'cases']()),
    'cuf' => fn () => count(call_user_func([$e, 'cases'])),
    'cufa' => fn () => call_user_func_array([$e, 'from'], ['a']),
    'cufa named' => fn () => call_user_func_array([$e, 'from'], ['value' => 'a']),
    'map' => fn () => array_map([$e, 'tryFrom'], ['a', 'z']),
    'static' => fn () => count($e::cases()),
    'first class' => fn () => count($e->cases(...)()),
    'fromCallable' => fn () => Closure::fromCallable([$e, 'from'])('b'),
    'is_callable' => fn () => [is_callable([$e, 'from']), is_callable([$u, 'from']), is_callable([$u, 'cases'])],
    'method_exists' => fn () => [method_exists($e, 'from'), method_exists($u, 'from'), method_exists($u, 'cases')],
    'reflection' => fn () => (new ReflectionMethod($e, 'from'))->invoke(null, 'a'),
    'reflection cases' => fn () => count((new ReflectionMethod($e, 'cases'))->invoke(null)),
    'pure' => fn () => count($u->cases()),
    'pure from' => fn () => $u->from('a'),
    'arity' => fn () => $e->from(),
    'too many' => fn () => $e->cases(1),
    'type' => fn () => $e->from([]),
    'nullsafe' => fn () => count($e?->cases()),
    'magic' => fn () => $e->other(),
];
foreach ($calls as $name => $f) {
    try {
        echo $name, ': ', json_encode($f()), "\n";
    } catch (Throwable $x) {
        echo $name, ': ', get_class($x), ': ', $x->getMessage(), "\n";
        $t = $x->getTrace()[0];
        echo '  ', $t['class'] ?? '', $t['type'] ?? '', str_starts_with($t['function'], '{closure') ? 'closure' : $t['function'], ' line ', $t['line'] ?? '-', "\n";
    }
}
