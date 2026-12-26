<?php
// ${...} with a constant name that is http_response_header.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
function http_response_header() {
    ${__FUNCTION__} = "OK";
    var_dump(${__FUNCTION__});
    echo ${'http_' . 'response_header'}, "\n";
    ${'http_' . 'response_header'} ??= 2;
    isset(${__FUNCTION__});
    $http_response_header = 3;
    echo ${__FUNCTION__}, "\n";
}
http_response_header();
class Q { function http_response_header($a) { echo ${__FUNCTION__} ?? 'none', "\n"; return ${__FUNCTION__ . 'x'} ?? 1; } }
(new Q)->http_response_header(1);
$f = function () { return ${__FUNCTION__}; };
