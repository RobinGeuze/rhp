<?php
// A date object hands json_encode() a copy of its properties, so a cycle
// through one ends at the depth limit; an array in the cycle, or another
// class's object, is still recognised.
error_reporting(E_ALL & ~E_DEPRECATED);
$cases = [
    new DateTime('2020-01-01 UTC'),
    new DateTimeImmutable('2020-01-01 UTC'),
    new DateTimeZone('UTC'),
    new DateInterval('P1D'),
    new DatePeriod(new DateTime('2020-01-01 UTC'), new DateInterval('P1D'), 2),
    new stdClass,
];
foreach ($cases as $o) {
    $o->x = $o;
    echo get_class($o), ': ';
    var_dump(json_encode($o));
    echo json_last_error_msg(), "\n";
    $o->x = [$o];
    var_dump(json_encode($o));
    echo json_last_error_msg(), "\n";
}
$i = new DateInterval('P1D');
$i->x = $i;
echo json_encode(['i' => $i], JSON_PARTIAL_OUTPUT_ON_ERROR, 3) === false ? "no\n" : "partial\n";
