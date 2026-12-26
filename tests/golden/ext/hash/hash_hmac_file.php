<?php
// hash_hmac_file(), new in 8.6: the HMAC of a file's contents.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
file_put_contents($f = sys_get_temp_dir().'/hf'.getmypid(), str_repeat('abc', 5000));
foreach (['md5','sha256','crc32','nope','xxh3','gost'] as $a) foreach (['k', str_repeat('k', 300)] as $k) try { var_dump(hash_hmac_file($a, $f, $k), bin2hex(hash_hmac_file($a, $f, $k, true))); var_dump(hash_hmac_file($a, $f, $k)===hash_hmac($a, file_get_contents($f), $k)); } catch (Throwable $e) { echo $e->getMessage(), "\n"; }
unlink($f); var_dump(hash_hmac_file('md5', '/nope/x', 'k')); echo new ReflectionFunction('hash_hmac_file');
