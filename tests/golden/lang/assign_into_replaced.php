<?php
// An error handler (or __toString) replaces the variable while one of its
// elements is being written: php goes on writing to the array it had fetched,
// so the variable keeps what the handler gave it.
class S
{
    public function __toString(): string
    {
        $GLOBALS['a'] = ['from toString'];
        return 's';
    }
}

function t(string $name, callable $f): void
{
    foreach ([null, ['new' => 1]] as $with) {
        set_error_handler(function ($n, $m) use ($with) {
            echo "[$m]";
            $GLOBALS['a'] = $with;
            return true;
        });
        echo $name, ': ';
        try {
            $f();
        } catch (Error $e) {
            echo '(', $e->getMessage(), ')';
        }
        restore_error_handler();
        echo ' ', json_encode($GLOBALS['a']), "\n";
    }
}

// The array is held while the handler runs.
t('append', function () { global $a; $a = [rand(1, 1)]; $r = $a[] = $undef; var_dump($r); });
t('append to an empty array', function () { global $a; $a = []; $a[] = $undef; });
t('nested append', function () { global $a; $a = ['q' => [rand(1, 1)]]; $a['q'][] = $undef; });
t('new key', function () { global $a; $a = ['x' => rand(1, 1)]; $a['y'] = $undef; });
t('null key', function () { global $a; $a = ['x' => rand(1, 1)]; $r = $a[null] = 3; var_dump($r); });
t('null key of null', function () { global $a; $a = null; $r = $a[null] = 3; var_dump($r); });
t('null key, undefined value', function () { global $a; $a = ['x' => rand(1, 1)]; $a[null] = $undef; });
t('null key first', function () { global $a; $a = ['x' => rand(1, 1)]; $r = $a[null]['z'] = 3; var_dump($r); });
t('two null keys', function () { global $a; $a = ['x' => rand(1, 1)]; $r = $a[null][null] = 3; var_dump($r); });
t('operator, null key', function () { global $a; $a = ['' => rand(1, 1)]; $r = $a[null] += 2; var_dump($r); });
t('operator, missing key', function () { global $a; $a = ['x' => rand(1, 1)]; $r = $a['m'] += 2; var_dump($r); });
t('operator, missing keys', function () { global $a; $a = ['x' => rand(1, 1)]; $r = $a['m']['n'] += 2; var_dump($r); });
t('$a[m]++', function () { global $a; $a = ['x' => rand(1, 1)]; $r = $a['m']++; var_dump($r); });
t('++$a[m]', function () { global $a; $a = ['x' => rand(1, 1)]; $r = ++$a['m']; var_dump($r); });
t('??=', function () { global $a; $a = [rand(1, 1)]; $r = $a[6] ??= $undef; var_dump($r); });

// An object that something else holds is written to.
t('property', function () {
    global $a;
    $a = $o = new stdClass;
    $a->p = rand(1, 1);
    $r = $a->p += '5x';
    var_dump($r, $o->p);
});
t('property, undefined operand', function () {
    global $a;
    $a = $o = new stdClass;
    $a->p = rand(1, 1);
    try {
        $a->p .= $undef;
    } finally {
        var_dump($o->p);
    }
});

// php only points to these elements.
t('element', function () { global $a; $a = [rand(1, 1)]; $a[0] = $undef; });
t('operator', function () { global $a; $a = [rand(1, 1)]; $a[0] += '5x'; });
t('nested operator', function () { global $a; $a = [[rand(1, 1)]]; $a[0][0] .= $undef; });
t('decrement', function () { global $a; $a = ['x' => null, 'y' => rand(1, 1)]; $a['x']--; });
$a = ['k' => 'v' . rand(1, 1)];
$a['k'] .= new S;
echo json_encode($a), "\n";

// Changed in place.
set_error_handler(function ($n, $m) {
    echo "[$m]";
    $GLOBALS['a']['seen'] = 1;
    return true;
});
$a = ['x' => rand(1, 1)]; $a['x'] = $undef; echo json_encode($a), "\n";
$a = ['x' => rand(1, 1)]; $a['y'] = $undef; echo json_encode($a), "\n";
$a = ['x' => rand(1, 1)]; $a['x'] += '5x'; echo json_encode($a), "\n";
$a = ['x' => rand(1, 1)]; $b = $a; $a['x'] += '5x'; echo json_encode([$a, $b]), "\n";
$a = ['x' => rand(1, 1)]; $b = $a; $a['x'] = $undef; echo json_encode([$a, $b]), "\n";
$a = ['x' => rand(1, 1)]; $a[] = $undef; echo json_encode($a), "\n";
$a = ['x' => rand(1, 1)]; $a[null] = 3; echo json_encode($a), "\n";
