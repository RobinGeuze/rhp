<?php
// pclose() of a stream popen() did not open.
$f = fopen('php://memory', 'w+');
var_dump(pclose($f));
var_dump(is_resource($f));
$p = popen('exit 3', 'r');
var_dump(pclose($p));
