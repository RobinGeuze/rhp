<?php
// The Error comes before the output fills the (default) memory limit.
$a = null;
for ($i = 0; $i < 5000; $i++) {
    $o = new stdClass;
    $o->n = [$a];
    $a = $o;
}
try {
    var_export($a, true);
    echo "exported\n";
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
echo "next\n";
