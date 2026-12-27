<?php
// An object with __toString() is DatePeriod's ISO string.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class S { function __construct(public $s) {} function __toString() { if ($this->s === null) { throw new Exception('no string'); } return $this->s; } }
foreach (new DatePeriod(new S('R1/2020-01-01T00:00:00Z/P1D')) as $d) { echo $d->format('c'), "\n"; }
foreach (new DatePeriod(new S('R1/2020-01-01T00:00:00Z/P1D'), DatePeriod::EXCLUDE_START_DATE) as $d) { echo $d->format('c'), "\n"; }
foreach ([fn () => new DatePeriod(new S('x')), fn () => new DatePeriod(new S(null)), fn () => new DatePeriod(new stdClass), fn () => new DatePeriod(new DateTime('2020-01-01'))] as $f) {
    try { $f(); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
}
set_error_handler(function ($n, $m) { throw new Exception($m); });
foreach ([new S(null), null] as $s) {
    try { new DatePeriod($s); } catch (TypeError $e) { echo get_class($e), ' after ', $e->getPrevious()->getMessage(), "\n"; }
}
