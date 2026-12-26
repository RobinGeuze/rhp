<?php
// Messages keep the bytes of what was refused, UTF-8 or not.
$b = "a\xffb\xc3";
$show = fn($m) => str_replace(["\xff", "\xc3"], ['<ff>', '<c3>'], $m) . (str_contains($m, "\u{fffd}") ? ' replaced' : '') . "\n";
set_error_handler(function ($n, $m) use ($show) { echo "[$n] ", $show($m); return true; });
foreach ([
    fn() => new DateTimeZone($b),
    fn() => new DateTimeZone("+99:99:$b"),
    fn() => new DateTimeZone("+100:00"),
    fn() => timezone_open($b),
    fn() => new DateTime($b),
    fn() => new DateInterval($b),
    fn() => new DateInterval("P\0$b"),
    fn() => DatePeriod::createFromISO8601String($b),
    fn() => DatePeriod::createFromISO8601String('R4'),
    fn() => ini_set('date.timezone', $b),
    fn() => (new DateTime)->$b,
    fn() => null->$b,
    fn() => (fn() => 1)->$b,
] as $f) {
    try {
        $f();
    } catch (Throwable $e) {
        echo get_class($e), ': ', $show($e->getMessage());
    }
}
