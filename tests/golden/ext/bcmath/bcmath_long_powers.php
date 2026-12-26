<?php
// Powers and quotients of long numbers, and the longest power php names.
function digits(int $n, int $seed): string
{
    mt_srand($seed);
    $s = (string) mt_rand(1, 9);
    while (strlen($s) < $n) {
        $s .= sprintf('%09d', mt_rand(0, 999999999));
    }
    return substr($s, 0, $n);
}
foreach ([[400, 380], [720, 360], [3000, 1500], [3000, 400], [9000, 4500], [9000, 8990]] as [$n, $d]) {
    $a = digits($n, $n);
    $b = digits($d, $d + 1);
    $q = bcdiv($a, $b);
    [$quot, $rem] = bcdivmod($a, "-$b", 0);
    echo "$n / $d: ", strlen($q), ' ', md5($q), ' ', $quot === "-$q" ? 'same' : 'differs', ' ', md5($rem), "\n";
    echo '  ', md5(bcdiv("0.$b", "-$a", 6000)), ' ', md5(bcdiv(bcmul($a, $b), $b, 50)), ' ', md5(bcmod($a, "$b.5", 9)), "\n";
}
foreach ([['7', 5000], ['-1.5', 2001], ['0.00001', 700], ['-1', 1001], ['10', 4000], ['1.000000001', 3000], ['2', -400], ['0.02', -300], ['-3', -3]] as [$b, $e]) {
    foreach ([0, 12, 3000] as $scale) {
        $r = bcpow($b, $e, $scale);
        echo "$b ** $e, $scale: ", strlen($r), ' ', substr($r, 0, 20), ' ', md5($r), "\n";
    }
}
foreach ([['0', PHP_INT_MAX], ['0', '0'], ['5', '-0'], ['100', '6148914691236517206'], ['-0.01', '6148914691236517206'],
    ['1.01', '-6148914691236517206'], ['0.12345678', '2049638230412172402'], ['12345678', '2305843009213693952'],
    ['0', '-1'], ['2', '9223372036854775808'], ['2', '1.5']] as [$b, $e]) {
    try {
        echo "$b ** $e = ", bcpow($b, $e), "\n";
    } catch (Error $error) {
        echo "$b ** $e: ", get_class($error), ': ', $error->getMessage(), "\n";
    }
}
