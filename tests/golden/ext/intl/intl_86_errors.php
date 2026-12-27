<?php
// The checks and messages php 8.6 changed or added in ext/intl.
function t(string $what, callable $f): void
{
    try {
        $r = $f();
        echo $what, ': ', is_object($r) ? get_class($r) : var_export($r, true), "\n";
    } catch (Throwable $e) {
        echo $what, ': ', get_class($e), ': ', $e->getMessage(), "\n";
    }
    if (intl_get_error_code() !== 0) {
        echo '  ', intl_get_error_code(), ' ', intl_get_error_message(), "\n";
    }
}
class NoString
{
}
class Text
{
    public function __construct(private string $s)
    {
    }
    public function __toString(): string
    {
        return $this->s;
    }
}
class Thrower
{
    public function __toString(): string
    {
        throw new DomainException('no string');
    }
}

echo "-- time zones that are no string\n";
$cal = new IntlGregorianCalendar('UTC', 'en_US');
$fmt = new IntlDateFormatter('en_US', timezone: 'UTC');
$o = new NoString();
t('intlcal_create_instance', fn() => intlcal_create_instance($o));
t('IntlCalendar::createInstance', fn() => IntlCalendar::createInstance($o));
t('IntlCalendar::setTimeZone', fn() => $cal->setTimeZone($o));
t('intlcal_set_time_zone', fn() => intlcal_set_time_zone($cal, $o));
t('new IntlGregorianCalendar', fn() => new IntlGregorianCalendar($o));
t('IntlDateFormatter::setTimeZone', fn() => $fmt->setTimeZone($o));
t('datefmt_set_timezone', fn() => datefmt_set_timezone($fmt, $o));
t('datefmt_create', fn() => datefmt_create('en_US', timezone: $o));
t('new IntlDateFormatter', fn() => new IntlDateFormatter('en_US', timezone: $o));
t('string object', fn() => $cal->setTimeZone(new Text('Europe/Amsterdam')));
t('throwing object', fn() => $cal->setTimeZone(new Thrower()));

echo "-- converter substitutes\n";
$long = str_repeat('?', 128);
t('127 bytes', fn() => UConverter::transcode('a', 'ascii', 'utf-8', ['to_subst' => str_repeat('?', 127)]));
t('128 bytes', fn() => UConverter::transcode('a', 'ascii', 'utf-8', ['to_subst' => $long]));
t('from_subst', fn() => UConverter::transcode('a', 'ascii', 'utf-8', ['from_subst' => $long]));

echo "-- idn, normalizer, break iterator\n";
t('variant', fn() => idn_to_ascii('example.com', IDNA_DEFAULT, 7));
t('form', fn() => Normalizer::normalize('a', 99));
t('getLocale', fn() => IntlBreakIterator::createWordInstance('en')->getLocale(5));

echo "-- number formatters\n";
t('style', fn() => numfmt_create('en_US', 1234));
t('pattern', fn() => numfmt_create('en_US', NumberFormatter::PATTERN_DECIMAL, "'"));
t('rules', fn() => numfmt_create('en_US', NumberFormatter::PATTERN_RULEBASED, 'x'));
$n = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
foreach ([PHP_INT_MAX, 2147483648, -2147483649, 3, 99, -1, 0] as $pos) {
    $p = $pos;
    t("parse at $pos", function () use ($n, &$p) { return $n->parse("\u{e9}12x", offset: $p); });
    var_dump($p);
    $p = $pos;
    t("numfmt_parse at $pos", function () use ($n, &$p) { return numfmt_parse($n, "12", NumberFormatter::TYPE_INT64, $p); });
    var_dump($p);
    $p = $pos;
    $c = 'unset';
    t("parseCurrency at $pos", function () use ($n, &$p, &$c) { return $n->parseCurrency('zzz', $c, $p); });
    var_dump($p, $c);
}
t('getSymbol', fn() => $n->getSymbol(-1));
t('setSymbol', fn() => $n->setSymbol(1000, 'x'));

echo "-- sorting with a collator\n";
$coll = new Collator('en_US');
foreach (['sort', 'asort'] as $m) {
    foreach ([Collator::SORT_REGULAR, Collator::SORT_STRING] as $flag) {
        foreach ([[new Text("\xff"), 'b', 'a'], [new Thrower(), 'b', 'a'], ['b', new Text('a'), new Text('c')]] as $a) {
            $was = $a;
            t("$m $flag", function () use ($coll, $m, $flag, &$a) { return $coll->$m($a, $flag); });
            var_dump($a === $was, $coll->getErrorCode(), $coll->getErrorMessage());
        }
    }
}

echo "-- date formatters\n";
foreach (['parse', 'localtime', 'parseToCalendar'] as $m) {
    foreach ([[], 'x', new NoString()] as $bad) {
        t($m, function () use ($fmt, $m, $bad) { return $fmt->$m('x', $bad); });
    }
}
$bad = 'x';
t('datefmt_parse', function () use ($fmt, &$bad) { return datefmt_parse($fmt, 'x', $bad); });
t('datefmt_localtime', function () use ($fmt, &$bad) { return datefmt_localtime($fmt, 'x', $bad); });
t('calendar type', fn() => datefmt_create('en_US', calendar: 7));
foreach ([IntlDateFormatter::GREGORIAN, IntlDateFormatter::PROLEPTIC_GREGORIAN] as $type) {
    $f = new IntlDateFormatter('en_US', IntlDateFormatter::FULL, IntlDateFormatter::FULL, 'UTC', $type, 'yyyy-MM-dd');
    var_dump($f->format(-20000000000), $f->getCalendar());
}

echo "-- a message that formats clears the global code, not the text\n";
var_dump(msgfmt_create('en', '{a'), intl_get_error_code());
var_dump(msgfmt_format_message('en', '{0}', ['x']), intl_get_error_code(), intl_get_error_message());

echo "-- a bad element of a localtime array fails the format\n";
$f = new IntlDateFormatter('en_US', IntlDateFormatter::SHORT, IntlDateFormatter::NONE, 'UTC');
foreach ([['tm_year' => 'x'], ['tm_mon' => 1 << 40, 'tm_mday' => 'x'], ['tm_year' => 100, 'tm_mday' => 1]] as $a) {
    var_dump($f->format($a), $f->getErrorMessage());
}
ini_set('intl.use_exceptions', 1);
try {
    $f->format(['tm_year' => 'x']);
} catch (IntlException $e) {
    do {
        echo $e->getMessage(), "\n";
    } while ($e = $e->getPrevious());
}
ini_set('intl.use_exceptions', 0);

echo "-- codes outside 32 bits\n";
var_dump(intl_is_failure(PHP_INT_MAX), intl_is_failure((1 << 32) + 1), intl_error_name(PHP_INT_MAX));
