<?php
// SQLite3::query() and querySingle(): the error's text depends on whether
// the result is used, and on enableExceptions().
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
$db = new SQLite3(':memory:');
$sql = 'select * from nope';
$db->query($sql);
$r = $db->query($sql);
$db->querySingle($sql);
$r = $db->querySingle($sql);
$r = $db->querySingle($sql, true);
$db->exec('bad');
$r = $db->prepare('bad');
$db->enableExceptions(true);
foreach ([
    function () use ($db, $sql) { $db->query($sql); },
    fn() => $db->query($sql),
    function () use ($db, $sql) { $db->querySingle($sql); },
    fn() => $db->querySingle($sql),
    fn() => $db->exec('bad'),
] as $f) {
    try {
        $f();
    } catch (Exception $e) {
        echo get_class($e), ' ', $e->getCode(), ': ', $e->getMessage(), "\n";
    }
}
