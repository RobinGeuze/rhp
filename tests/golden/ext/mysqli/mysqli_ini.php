<?php
// The settings of mysqli, mysqlnd and pdo_mysql, and what ini_set refuses.
foreach (['mysqli', 'mysqlnd', 'pdo_mysql'] as $ext) {
    foreach (ini_get_all($ext) as $name => $v) {
        // The build's socket.
        echo $name, ' ', str_ends_with($name, 'default_socket') ? $v['access'] : json_encode($v), "\n";
    }
}
foreach ([
    ['mysqli.default_port', '3307'], ['mysqli.default_port', '-1'], ['mysqli.default_port', '65536'],
    ['mysqli.max_links', '3'], ['mysqli.default_host', 'example'], ['mysqli.allow_local_infile', '1'],
    ['mysqlnd.net_cmd_buffer_size', '4095'], ['mysqlnd.net_cmd_buffer_size', '8192'],
    ['mysqlnd.collect_statistics', '0'], ['mysqlnd.net_read_timeout', '5'],
] as [$name, $value]) {
    echo $name, '=', $value, ' ';
    var_dump(ini_set($name, $value), ini_get($name));
}
