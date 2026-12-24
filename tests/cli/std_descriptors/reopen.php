<?php
// fopen('php://std*') is a stream of its own on the process's descriptor;
// closing the constant closes the descriptor.
$a = fopen('php://stdin', 'r');
fclose($a);
echo fgets(STDIN);
$o = fopen('php://stdout', 'w');
fwrite($o, "second\n");
fclose($o);
echo "still open\n";
fclose(STDIN);
$e = @fopen('php://stdin', 'r');
var_dump($e, error_get_last()['message']);
// The descriptor's number is free again.
$f = fopen(__FILE__, 'r');
echo fgets($f);
