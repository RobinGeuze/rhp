<?php
// request_parse_body() parsing again keeps the uploads tracked.
$f = $_FILES['f']['tmp_name'];
var_dump(is_uploaded_file($f));
try { request_parse_body(); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
var_dump(is_uploaded_file($f), file_exists($f));
$dest = sys_get_temp_dir() . '/rhp-upload-reparse-' . getmypid() . '.txt';
var_dump(move_uploaded_file($f, $dest), file_get_contents($dest));
unlink($dest);
