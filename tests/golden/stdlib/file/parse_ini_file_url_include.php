<?php
// Without allow_url_include parse_ini_file() opens no URL inside a
// php://filter one, nor standard input or a descriptor.
class W {
    public $context;
    public $read = 0;
    function stream_open($p, $m, $o, &$op) { return true; }
    function stream_read($n) { return $this->read++ ? '' : 'u=1'; }
    function stream_eof() { return (bool)$this->read; }
    function stream_stat() { return []; }
    function stream_set_option($a, $b, $c) { return false; }
}
stream_wrapper_register('vfs', 'W');
stream_wrapper_register('rem', 'W', STREAM_IS_URL);
$ini = sys_get_temp_dir() . '/rhp_url_include.ini';
file_put_contents($ini, 'a=1');
$up = 'php://filter/read=string.toupper/resource=';
foreach ([
    'php://filter/resource=data:,a=1', $up . 'data:,a=1', $up . 'DATA:,a=1', $up . 'data://text/plain,a=1',
    'PHP://FILTER/read=string.toupper/resource=data:,a=1', "php://filter/read=string.rot13/resource={$up}data:,a=1",
    $up . 'http://127.0.0.1:1/', $up . 'rem://x', $up . 'vfs://x', $up . $ini,
    "php://filter/read=string.rot13/resource=$up$ini", $up . 'php://memory',
    'php://stdin', 'PHP://STDIN', 'php://fd/0', 'php://input', $up . 'php://stdin', $up . 'php://input', $up . 'php://fd/0',
] as $u) {
    echo '== ', str_replace($ini, 'INI', $u), "\n", json_encode(@parse_ini_file($u)), ' ';
    echo error_get_last()['message'] ?? '', "\n";
    error_clear_last();
}
unlink($ini);
