<?php
// Time\Duration: the object cache, parameter parsing, serialization data.
use Time\Duration;

set_error_handler(function ($no, $msg) { echo "E$no: $msg\n"; return true; });

function t(callable $f): void {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        do {
            echo $e::class, ': ', $e->getMessage(), "\n";
        } while ($e = $e->getPrevious());
    }
}

$a = Duration::fromSeconds(5);
var_dump($a === Duration::fromMilliseconds(5000), $a === Duration::fromSeconds(5, 1), $a === Duration::fromSeconds(5));
var_dump($a == Duration::fromSeconds(5), $a < Duration::fromSeconds(6), $a == new stdClass);
$b = $a->negate();
var_dump($b->absolute() === $b->absolute(), $a->absolute() === $a, $b->negate() === $a);
var_dump($a->add($b), clone $b, (array) $b, json_encode($b));
var_export($b);
echo "\n";

t(fn() => Duration::fromSeconds(-1, []));
t(fn() => Duration::fromSeconds(1, []));
t(fn() => Duration::fromSeconds("7", "8"));
t(fn() => Duration::fromSeconds(1.5));
t(fn() => Duration::fromSeconds(1, 1000000000));
t(fn() => Duration::fromSeconds());
t(fn() => Duration::fromSeconds(1, 2, 3));
t(fn() => Duration::fromSeconds(nanoseconds: 3, seconds: 4));
t(fn() => Duration::fromSeconds(9223372036));
t(fn() => Duration::fromMinutes(PHP_INT_MAX));
t(fn() => Duration::fromHours(PHP_INT_MAX));
t(fn() => Duration::fromIso8601DurationString("PT5S\0"));
t(fn() => Duration::fromIso8601DurationString("PT1H5S"));
t(fn() => Duration::fromIso8601DurationString("P1D"));
t(fn() => Duration::fromIso8601DurationString("R5/PT1H"));
t(fn() => Duration::fromIso8601DurationString(""));
t(fn() => $a->add(1));
t(fn() => $a->divideBy(0));
t(fn() => $a->divideBy(-1));
t(fn() => $a->multiplyBy(PHP_INT_MAX));
t(fn() => Duration::compare($a, null));

foreach ([
    ['seconds' => '1'],
    ['seconds' => 1.0, 'nanoseconds' => 0, 'negative' => false],
    ['seconds' => 1, 'nanoseconds' => 0, 'negative' => null],
    [5 => 1],
    ['foo' => 1],
    ["\0*\0seconds" => 1, "\0Foo\0nanoseconds" => 2, 'negative' => true],
    ["\0*\0foo" => 1],
    ["\0abc" => 1],
    ['seconds' => 9223372036, 'nanoseconds' => 0, 'negative' => false],
] as $data) {
    $s = serialize($data);
    t(fn() => unserialize('O:13:"Time\Duration"' . substr($s, 1)));
}
t(fn() => $a->__unserialize(5));
t(fn() => $a->__unserialize(['seconds' => 5]));

echo new ReflectionClass(Duration::class);
echo new ReflectionClass(Time\TimeException::class)->getParentClass()->getName(), "\n";
t(fn() => get_class(new Time\TimeException("x")));
t(function () use ($a) { unset($a->seconds); });
t(function () use ($a) { $a->foo = 1; });
t(function () use ($a) { $x = &$a->seconds; });
t(fn() => clone($a, ['foo' => 2]));
foreach ($a as $k => $v) {
    echo "$k=", var_export($v, true), "\n";
}
