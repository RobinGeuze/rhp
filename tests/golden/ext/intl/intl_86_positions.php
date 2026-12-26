<?php
// Offsets passed by reference, statuses and messages of ext/intl's calls.
function t(string $what, callable $f): void
{
    try {
        $r = $f();
        echo $what, ': ', is_object($r) ? get_class($r) : var_export($r, true), "\n";
    } catch (Throwable $e) {
        do {
            echo $what, ': ', get_class($e), ': ', bin2hex(preg_replace('/^[ -~]*/', '', $e->getMessage())), ' ', preg_replace('/[^ -~]/', '?', $e->getMessage()), "\n";
        } while ($e = $e->getPrevious());
    }
    // ICU's warnings depend on its version.
    if (str_contains(intl_get_error_message(), '():')) {
        echo '  ', intl_get_error_code(), ' ', intl_get_error_message(), "\n";
    }
}

echo "-- an unset variable is an offset of 0\n";
$n = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
$c = new NumberFormatter('en_US', NumberFormatter::CURRENCY);
var_dump($n->parse('12.5 abc', NumberFormatter::TYPE_DOUBLE, $a), $a);
var_dump($n->parse('12 abc', offset: $b), $b);
$d = null;
var_dump(numfmt_parse($n, '12 abc', NumberFormatter::TYPE_INT32, $d), $d);
var_dump($c->parseCurrency('$5.00 x', $cur, $e), $cur, $e);
var_dump(numfmt_parse_currency($c, '$5.00 x', $cur, $g), $g);
var_dump($n->parse('12 abc'), $c->parseCurrency('$5.00 x', $cur));
$p = null;
var_dump($n->parse('abc', NumberFormatter::TYPE_INT64, $p), $p);
$s = new NumberFormatter('en_US', NumberFormatter::SPELLOUT);
foreach ([-1, -5] as $p) {
    var_dump($s->parse('two', NumberFormatter::TYPE_INT64, $p), $p, $s->getErrorCode());
}

echo "-- a text that does not convert still writes the offset\n";
$f = new IntlDateFormatter('en_US', IntlDateFormatter::SHORT, IntlDateFormatter::NONE, 'UTC');
foreach (['1', 1.0, null] as $p) {
    foreach (["\u{e9}", "\u{e9}\xff"] as $text) {
        foreach (['parse', 'localtime', 'parseToCalendar'] as $m) {
            $q = $p;
            var_dump($f->$m($text, $q), $q);
        }
    }
}

echo "-- the status of formatCurrency()\n";
foreach (['EUR', 'E', '', "\xff"] as $code) {
    t('formatCurrency ' . bin2hex($code), fn() => $c->formatCurrency(1.5, $code));
    var_dump(max($c->getErrorCode(), 0), $c->getErrorCode() === intl_get_error_code());
}

echo "-- MessageFormatter's error getters keep the global error\n";
$m = new MessageFormatter('en', '{0,number}');
t('parse', fn() => $m->parse('zz'));
t('getErrorCode', fn() => $m->getErrorCode());
t('getErrorMessage', fn() => $m->getErrorMessage());
t('msgfmt_get_error_code', fn() => msgfmt_get_error_code($m));

echo "-- locales\n";
foreach (['i-klingon', "\xff"] as $l) {
    t('range', fn() => IntlNumberRangeFormatter::createFromSkeleton('', $l, 0, 0));
    t('number', fn() => new NumberFormatter($l, NumberFormatter::DECIMAL));
    t('list', fn() => new IntlListFormatter($l));
}
t('date', fn() => new IntlDateFormatter("\xff\xfe"));

echo "-- arguments\n";
t('Spoofchecker', fn() => new Spoofchecker(1));
t('reasonText', fn() => UConverter::reasonText(1 << 32));
$u = new UConverter('UTF-8', 'ISO-8859-1');
$err = 'kept';
t('toUCallback', function () use ($u, &$err) { return $u->toUCallback(PHP_INT_MIN, 'a', 'b', $err); });
var_dump($err);
t('formatObject', fn() => IntlDateFormatter::formatObject(true));
t('resource', fn() => resourcebundle_get(new ResourceBundle('en', null), "a\0b"));
class NoParent extends Collator
{
    public function __construct()
    {
    }
}
foreach ([0, 1] as $on) {
    ini_set('intl.use_exceptions', $on);
    t('collator', fn() => (new NoParent())->getStrength());
}
