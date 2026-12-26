<?php
// The settings of session.upload_progress and what they refuse.
foreach (ini_get_all('session', false) as $k => $v) {
    if (str_contains($k, 'upload_progress')) {
        echo "$k = ", var_export($v, true), "\n";
        var_dump(ini_set($k, '1'));
    }
}
