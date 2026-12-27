<?php
// Zero or one element: no comparison, so no conversion to string either.
var_dump(array_unique([new stdClass]), array_unique(['k' => [1]]), array_unique([]));
try {
    array_unique([new stdClass, 1]);
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
