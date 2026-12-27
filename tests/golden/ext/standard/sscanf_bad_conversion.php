<?php
// The bad conversion's character in sscanf()'s error, whatever it is.
foreach (["%\0", "%y", "%", "%\xff", "%1\$", "%z %s"] as $f) try { var_dump(sscanf("abc", $f)); } catch (Throwable $e) { echo json_encode($e->getMessage(), JSON_INVALID_UTF8_SUBSTITUTE), "\n"; }
