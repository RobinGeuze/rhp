<?php
foreach (getallheaders() as $k => $v) {
    echo gettype($k), " $k=$v\n";
}
echo $_SERVER['REQUEST_METHOD'], ' ', file_get_contents('php://input');
