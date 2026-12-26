<?php
$streams = ['STDIN' => STDIN, 'STDOUT' => STDOUT, 'STDERR' => STDERR, 'php://stdin' => fopen('php://stdin', 'r'), 'php://fd/0' => fopen('php://fd/0', 'r'), 'php://stdout' => fopen('php://stdout', 'w')];
$out = '';
foreach ($streams as $name => $h) {
    $out .= $name . ' ' . json_encode([stream_get_meta_data($h), stream_supports_lock($h), stream_set_timeout($h, 5), stream_isatty($h), @fseek($h, 1), @ftell($h), @ftruncate($h, 0), stream_is_local($h), get_resource_type($h)]) . "\n";
}
$out .= json_encode([fgets(STDIN), stream_get_meta_data(STDIN)['unread_bytes']]) . "\n";
$out .= json_encode([fread(STDIN, 10), stream_get_meta_data(STDIN)['timed_out']]) . "\n";
fwrite(STDERR, $out);
var_dump(stream_socket_sendto(STDOUT, 'sent'), stream_get_contents(STDIN));
