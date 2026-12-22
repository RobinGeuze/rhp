<?php
// getTransitions() for a period after the zone's last stored transition
// starts at the period's own year, however far away.
$z = new DateTimeZone('Europe/Amsterdam');
foreach ([[2147483647, 2200000000], [9e11, 9e11 + 4e7], [-1e12, -1e12 + 4e7]] as [$b, $e]) {
    foreach ($z->getTransitions((int)$b, (int)$e) as $t) {
        echo $t['ts'], ' ', $t['time'], ' ', $t['offset'], ' ', $t['abbr'], "\n";
    }
    echo "--\n";
}
var_dump(count($z->getTransitions(5000000000, 4000000000)));
