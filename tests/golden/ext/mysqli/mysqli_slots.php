<?php
// Reads and writes of the properties go to handlers in php, references,
// compound assignments and unsets to the slot, which no read shows.
function t(string $name, Closure $f): void
{
    try {
        $r = json_encode($f());
    } catch (Throwable $e) {
        $r = get_class($e) . ': ' . $e->getMessage();
    }
    echo $name, ': ', $r, "\n";
}

$m = mysqli_init();
t('unset', function () use ($m) {
    unset($m->errno);
    return $m->errno;
});
t('reference', function () use ($m) {
    $r = &$m->errno;
});
t('increment', fn() => $m->errno++);
t('compound', fn() => $m->error .= 'x');
t('dimension', function () use ($m) {
    $m->error_list[] = 1;
    return $m->error_list;
});

$d = new mysqli_driver();
t('driver |=', function () use ($d) {
    $d->report_mode |= 4;
    return $d->report_mode;
});
t('driver reference', function () use ($d) {
    $r = &$d->report_mode;
    $r = 1;
    return $d->report_mode;
});
t('driver =', function () use ($d) {
    $d->report_mode = 1;
    return $d->report_mode;
});
t('driver null', fn() => $d->report_mode = null);

// isset(), empty() and ?? read quietly.
foreach (['errno', 'affected_rows', 'info'] as $p) {
    t("quiet $p", fn() => [isset($m->$p), empty($m->$p), $m->$p ?? 'none', $m->$p[0] ?? 'none']);
    t("read $p", fn() => $m->$p);
}

// An element that is a reference is no object to mysqli_poll().
t('poll', function () use ($m) {
    $read = [&$m];
    $error = $reject = [];
    return mysqli_poll($read, $error, $reject, 0);
});
t('poll', function () {
    $read = [mysqli_init()];
    $error = $reject = [];
    return mysqli_poll($read, $error, $reject, 0);
});
