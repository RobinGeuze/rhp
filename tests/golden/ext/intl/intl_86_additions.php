<?php
// What php 8.6 added to ext/intl: number ranges, keyword names, skeletons
// of patterns and Spoofchecker's skeletons and bidirectional checks.
set_error_handler(function (int $no, string $msg): bool {
    echo "[$no] $msg\n";
    return true;
});
function t(string $what, callable $f): void
{
    try {
        $r = $f();
        echo $what, ': ', is_object($r) ? get_class($r) : var_export($r, true), "\n";
    } catch (Throwable $e) {
        echo $what, ': ', get_class($e), ': ', $e->getMessage(), ' (', $e->getCode(), ")\n";
    }
    if (intl_get_error_code() !== 0) {
        echo '  ', intl_get_error_code(), ' ', intl_get_error_message(), "\n";
    }
}

echo "-- IntlNumberRangeFormatter\n";
$c = new ReflectionClass('IntlNumberRangeFormatter');
var_dump($c->isFinal(), $c->isCloneable(), $c->getConstants());
foreach ($c->getMethods() as $m) {
    echo $m;
}
$make = fn($skel = '', $loc = 'en_US', $collapse = 0, $fallback = 0) =>
    IntlNumberRangeFormatter::createFromSkeleton($skel, $loc, $collapse, $fallback);
t('new', fn() => new IntlNumberRangeFormatter());
t('constructor', fn() => $c->getConstructor()->invoke($make()));
t('without constructor', fn() => $c->newInstanceWithoutConstructor());
t('clone', fn() => clone $make());
t('serialize', fn() => serialize($make()));
t('property', function () use ($make) { $make()->x = 1; });
t('locale length', fn() => $make('', str_repeat('a', 200)));
t('locale', fn() => $make('', 'xx-invalid-locale-name'));
t('collapse', fn() => $make('', 'en_US', 9));
t('fallback', fn() => $make('', 'en_US', 0, 9));
foreach ([false, true] as $exceptions) {
    ini_set('intl.use_exceptions', $exceptions);
    t('skeleton', fn() => $make('no such skeleton'));
}
ini_set('intl.use_exceptions', false);
$f = $make('.00');
var_dump($f->format(1, 2.5), $f->format(-3, PHP_INT_MAX), $f->format(4, 4), $f->getErrorCode(), $f->getErrorMessage());
foreach (range(0, 3) as $fallback) {
    var_dump($make('', 'en_US', IntlNumberRangeFormatter::COLLAPSE_NONE, $fallback)->format(7, 7));
}
t('type', fn() => $f->format('x', 1));

echo "-- keyword names\n";
t('keyword', fn() => Locale::getDisplayKeyword('calendar', 'en'));
t('unknown keyword', fn() => locale_get_display_keyword('nosuch', 'en'));
t('value', fn() => Locale::getDisplayKeywordValue('de_DE@currency=EUR', 'currency', 'en'));
t('missing value', fn() => locale_get_display_keyword_value('de_DE', 'currency', 'en'));
t('long name', fn() => Locale::getDisplayKeywordValue(str_repeat('a', 200), 'currency'));
t('NUL', fn() => Locale::getDisplayKeyword("a\0b"));
t('NUL 2', fn() => locale_get_display_keyword_value('en', "a\0b"));
t('NUL 3', fn() => locale_get_display_keyword_value('en', 'a', "\0"));

echo "-- pattern skeletons\n";
foreach (['yyyy-MM-dd', 'd MMMM y HH:mm:ss', "EEEE 'at' h a", '', "\xff"] as $p) {
    t('skeleton', fn() => IntlDatePatternGenerator::getSkeleton($p));
    t('base', fn() => IntlDatePatternGenerator::getBaseSkeleton($p));
}

echo "-- Spoofchecker\n";
$s = new Spoofchecker();
t('skeleton', fn() => $s->getSkeleton("p\u{430}ypal"));
t('same', fn() => $s->getSkeleton('paypal') === $s->getSkeleton("p\u{430}yp\u{430}l"));
t('empty', fn() => $s->getSkeleton(''));
t('bad UTF-8', fn() => $s->getSkeleton("\xff"));
t('bidi', fn() => bin2hex($s->getBidiSkeleton(Spoofchecker::RTL, "\u{5d0}1")));
t('bidi bad UTF-8', fn() => $s->getBidiSkeleton(Spoofchecker::LTR, "\xff"));
t('direction', fn() => $s->getBidiSkeleton(5, 'a'));
t('confusable direction', fn() => $s->areBidiConfusable(5, 'a', 'a'));
foreach ([Spoofchecker::LTR, Spoofchecker::RTL] as $dir) {
    $code = null;
    t('confusable', function () use ($s, $dir, &$code) { return $s->areBidiConfusable($dir, 'paypal', "p\u{430}ypal", $code); });
    var_dump($code);
    t('different', function () use ($s, $dir, &$code) { return $s->areBidiConfusable($dir, 'a', 'b', $code); });
    var_dump($code);
}
t('checks', fn() => $s->setChecks(-1));
