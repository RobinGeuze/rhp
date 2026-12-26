<?php
// The properties of mysqli's classes come from handlers in php: foreach and
// Reflection do not take them for hooked ones.
class Link extends mysqli
{
    public $own = 1;
}
foreach ([new mysqli_driver, mysqli_init(), new Link] as $o) {
    $c = new ReflectionClass($o);
    echo $c->getName(), ' ', str_contains((string) $c, '<iterateable>') ? 'iterateable' : 'plain', "\n";
    foreach ($o as $k => $v) {
        var_dump($k, $v);
    }
    foreach ($o as $k => &$r) {
        var_dump($k, $r);
    }
    unset($r);
}
foreach (['mysqlnd', 'mysqli', 'pdo_mysql'] as $e) {
    $e = new ReflectionExtension($e);
    echo $e->getName(), ' ', json_encode($e->getDependencies()), "\n";
}
var_dump(phpversion('mysqlnd') === mysqli_get_client_info());
