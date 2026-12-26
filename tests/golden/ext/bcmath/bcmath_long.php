<?php
// Numbers of many digits, and scales and precisions far past the digits of
// the number: the length and a hash of each result.
use BcMath\Number;

function show(string $what, string|int|array $r): void {
    foreach ((array)$r as $v) {
        echo $what, ': ', is_int($v) ? $v : strlen($v) . ' ' . md5($v), "\n";
    }
}
// Built so that runs of 0 and 9 cross every place in the number.
function digits(int $n, int $seed): string {
    $s = (string)$seed;
    while (strlen($s) < $n) {
        $seed = ($seed * 1103515245 + 12345) & 0x7fffffff;
        $s .= match ($seed >> 16 & 7) { 0 => '000000000000', 1 => '99999999999', default => (string)$seed };
    }
    return substr($s, 0, $n);
}
$a = digits(100000, 7);
$b = digits(99990, 5);
$c = digits(1000, 3);
$d = digits(997, 8);
show('add', bcadd($a, $b));
show('add fraction', bcadd("-0.$a", "$c.$b", 100000));
show('sub', bcsub($b, $a));
show('comp', [bccomp($a, $b), bccomp($a, "{$a}.0"), bccomp("-$a.1", "-$a.2", 1), bccomp("0.$a", "0.{$a}1", 100001)]);
show('mul', bcmul($a, $b));
show('mul fraction', bcmul("-$c.$d", "0.$c", 1500));
show('div', bcdiv("$c$d", "0.$d", 300));
show('div short', bcdiv($a, '-7', 20));
show('divmod', bcdivmod("$c$c.$d", "-$d", 400));
show('mod', bcmod($a, '97'));
show('pow', [bcpow($c, '7'), bcpow("0.$d", '3', 2000), bcpow('3', '5000'), bcpow('1.5', '-90', 500)]);
show('powmod', bcpowmod(substr($c, 0, 90), substr($d, 0, 80), substr($a, 0, 91)));
show('sqrt', [bcsqrt($c, 100), bcsqrt(bcmul($c, $c), 1000), bcsqrt('0.0000000000000000004', 30)]);
show('floor, ceil', [bcfloor("-$a.$c"), bcceil("$a.$c")]);
foreach (RoundingMode::cases() as $mode) {
    show("round $mode->name", [bcround("$a.$c", 500, $mode), bcround("-$a", -50000, $mode), bcround('9', -100000, $mode)]);
}
show('large scale', [bcdiv('1', '1', 1000000), bcdiv('1', '3', 1000000), bcdiv($c, $c, 1000000), bcsqrt('6.25', 1000000)]);
$n = new Number("$a.$c");
show('Number', [(string)($n + $b), (string)($n * $c), (string)$n->round(-99999), (string)$n->floor(), $n <=> new Number("$a.{$c}0")]);
