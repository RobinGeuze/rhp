<?php
// Past maxmemory a php://temp stream is a plain file, whatever its mode; the
// limit is read by strtol().
foreach (['r', 'a', 'a+', 'w'] as $m) {
    $f = fopen('php://temp/maxmemory:10', $m);
    echo "$m: "; var_dump(@fwrite($f, 'hello'), @fwrite($f, ' world!'), ftell($f));
    fseek($f, 2); var_dump(@fwrite($f, 'XY')); rewind($f); var_dump(stream_get_contents($f));
}
foreach ([' 7', '+7x', '-0', 'x', '99999999999999999999', '-5'] as $n) {
    try { $f = fopen("php://temp/maxmemory:$n", 'w+'); fwrite($f, '123456'); var_dump($n, sprintf('%o', fstat($f)['mode'])); }
    catch (ValueError $e) { echo $e->getMessage(), "\n"; }
}
