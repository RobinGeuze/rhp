<?php
// An enum's from(), tryFrom() and cases() are methods like any other: a trace
// shows them, named arguments and unpacking work, an instance can call them.
function t(callable $f): void {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ": ", str_replace(__DIR__ . "/", "", $e->getMessage()), " (", basename($e->getFile()), ":", $e->getLine(), ")
";
        foreach ($e->getTrace() as $i => $f) {
            if (($f["function"] ?? "") === "t") { break; }
            $args = array_map(fn($a) => is_object($a) ? get_class($a) : json_encode(is_string($a) ? basename($a) : $a, JSON_INVALID_UTF8_SUBSTITUTE), $f["args"] ?? []);
            foreach (array_keys($args) as $k) { if (is_string($k)) { $args[$k] = "$k: $args[$k]"; } }
            $name = str_contains($f["function"], "{closure") ? "{closure}" : $f["function"];
            echo "  #$i ", isset($f["line"]) ? "line $f[line]" : "[internal]", " ", $f["class"] ?? "", $f["type"] ?? "", $name, "(", implode(", ", $args), ")
";
        }
    }
}

enum E: string { case A = 'a'; case B = '1.5'; }
enum I: int { case One = 1; }
enum U { case X; }
class S { public function __toString(): string { throw new Exception('no string'); } }
class A { public function __toString(): string { return 'a'; } }

set_error_handler(function ($no, $msg) { echo "  $msg\n"; return true; });
t(fn() => E::from('zz'));
t(fn() => E::from(1.25));
t(fn() => E::tryFrom(1.5));
t(fn() => E::from(new S));
t(fn() => E::from(new A));
t(fn() => E::from([]));
t(fn() => E::from());
t(fn() => E::from(1, 2));
t(fn() => E::cases(1));
t(fn() => I::from('zz'));
t(fn() => I::from('2'));
t(fn() => I::from('1'));
t(fn() => E::from(value: 'a'));
t(fn() => E::from(value: 'q'));
t(fn() => E::from(valu: 'q'));
t(fn() => E::from('a', value: 'q'));
t(fn() => E::from(...['q']));
t(fn() => E::from(...['value' => 'q']));
t(fn() => E::cases(...[]) === E::cases());
t(fn() => E::A->from('q'));
t(fn() => E::A->tryFrom('a'));
t(fn() => E::A->from(value: 'q'));
t(fn() => E::A->cases() === E::cases());
t(fn() => U::X->from('q'));
t(fn() => U::from('q'));
t(fn() => array_map('E::from', ['a', 'zz']));
t(fn() => array_map([E::A, 'from'], ['zz']));
t(fn() => call_user_func([E::class, 'from'], 'zz'));
t(fn() => call_user_func_array([E::class, 'from'], ['zz']));
t(fn() => (new ReflectionMethod('E', 'from'))->invoke(null, 'zz'));
t(fn() => (new ReflectionMethod('E', 'tryFrom'))->invokeArgs(null, ['value' => 'a']));
t(fn() => iterator_apply(new ArrayIterator([1]), [E::class, 'from'], ['zz']));
t(fn() => is_callable([E::A, 'from']));
set_error_handler(function ($no, $msg) { throw new ErrorException($msg); });
t(fn() => I::from(1.5));
t(fn() => E::from(null));
