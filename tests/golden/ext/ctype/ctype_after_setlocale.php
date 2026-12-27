<?php
// After setlocale() ctype asks the C library about the new locale.
$count = function () {
    foreach (['alnum', 'alpha', 'cntrl', 'digit', 'graph', 'lower', 'print', 'punct', 'space', 'upper', 'xdigit'] as $c) {
        $n = 0;
        for ($i = 0; $i < 256; $i++) {
            $n += (int) ("ctype_$c")(chr($i));
        }
        echo "$c $n ";
    }
    echo "\n";
};
foreach (['C', 'POSIX'] as $l) {
    var_dump(setlocale(LC_CTYPE, $l) !== false);
    $count();
    var_dump(ctype_alnum("\xe4"), ctype_alpha("a\xe4"), ctype_upper("\xc4"), ctype_alpha('abc'));
}
