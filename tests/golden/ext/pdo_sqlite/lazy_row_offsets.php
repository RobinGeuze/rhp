<?php
// PDORow: an offset that is no integer is converted to a string, and a
// numeric string is a column number.
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
class Name
{
    function __toString()
    {
        return 'a';
    }
}
$db = new PDO('sqlite::memory:');
$row = $db->query('SELECT 1 AS a, 0 AS b, NULL AS c, 7 AS "1.5"')->fetch(PDO::FETCH_LAZY);
foreach ([0, 1, '1', ' 1', '01', '1 ', '1x', '1.5', 1.0, true, null, [], new Name, new stdClass] as $offset) {
    echo is_object($offset) ? get_class($offset) : json_encode($offset), "\n";
    try {
        var_dump($row[$offset]);
        var_dump(isset($row[$offset]), empty($row[$offset]));
    } catch (Error $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
foreach (['a', 'b', 'c', 'd', 'queryString'] as $name) {
    var_dump(property_exists($row, $name));
}
