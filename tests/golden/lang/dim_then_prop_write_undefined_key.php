<?php
// A property write on a missing element makes the element without a warning.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
$arr=[]; try { $arr["nope"]->n = 4; } catch (Error $e) { echo $e->getMessage(), "
"; } var_dump($arr);
