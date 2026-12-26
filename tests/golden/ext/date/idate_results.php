<?php
// Every number idate() can give is a result, -1 included; only a format it
// does not know is an error.
date_default_timezone_set('Etc/GMT+1');
foreach (['Y', 'y', 'Z', 'N', 'o', 'B', 'U', 'I', 't'] as $f) {
    var_dump(idate($f, -62198755200), idate($f, -1));
}
foreach (['x', '', 'YY', "\0", "Y\0"] as $f) {
    try {
        var_dump(@idate($f, 0));
    } catch (ValueError $e) {
        echo $e->getMessage(), "\n";
    }
}
