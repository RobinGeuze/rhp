<?php
// Each validation error's context is the rest of the URL. Collecting the
// errors stops at memory_limit, before all the copies exist.
ini_set('display_errors', '0');
ini_set('log_errors', '0');
ini_set('memory_limit', '16M');

register_shutdown_function(function () {
    echo strstr(error_get_last()['message'], ' (tried', true), "\n";
    var_dump(memory_get_peak_usage() < 18 << 20);
    // The parser still works.
    $url = Uri\WhatWg\Url::parse('http://h/|', null, $errors);
    echo $url->toAsciiString(), ' ', count($errors), ' ', $errors[0]->context, "\n";
});

// (few enough errors: no crossing)
Uri\WhatWg\Url::parse('http://h/' . str_repeat('|', 1000), null, $errors);
echo count($errors), ' ', strlen($errors[0]->context), ' ', strlen($errors[999]->context), "\n";
unset($errors);

try {
    new Uri\WhatWg\Url('http://' . str_repeat('@', 40000));
    echo "not reached\n";
} finally {
    echo "not reached either\n";
}
