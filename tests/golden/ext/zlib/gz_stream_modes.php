<?php
// Streams over compressed files whose mode does not say what it seems to,
// writes to a stream that reads, gaps, and damaged data.
$gz = tempnam(sys_get_temp_dir(), 'gzm');
$quiet = fn(int $no, string $msg): bool => (bool) print("  [$no] " . str_replace($gz, 'FILE', $msg) . "\n");
set_error_handler($quiet);

echo "rw reads the file, and writes nothing\n";
foreach (['gzopen', fn($f, $m) => fopen("compress.zlib://$f", $m)] as $open) {
    foreach (['rw', 'rw9'] as $mode) {
        file_put_contents($gz, gzencode('precious'));
        $h = $open($gz, $mode);
        var_dump(fread($h, 100));
        fclose($h);
        var_dump(gzdecode(file_get_contents($gz)));
        $h = $open($gz, $mode);
        fwrite($h, 'new');
        fclose($h);
        var_dump(gzdecode(file_get_contents($gz)));
    }
}
unlink($gz);
var_dump(gzopen($gz, 'rw'), file_exists($gz));

echo "writes to a stream that reads\n";
file_put_contents($gz, gzencode("line one\nline two\n"));
$h = gzopen($gz, 'r');
var_dump(gzwrite($h, 'abc'), gztell($h), gzgets($h), gzputs($h, 'abc'), gztell($h), gzclose($h));
var_dump(gzfile($gz));

echo "a gap is filled with zero bytes\n";
foreach (['w', 'wb', 'w9', 'a'] as $mode) {
    @unlink($gz);
    $h = gzopen($gz, $mode);
    var_dump(gzwrite($h, 'start'), gzseek($h, 9), gztell($h), gzwrite($h, 'X'), gzseek($h, 3, SEEK_CUR), gztell($h));
    var_dump(gzclose($h), addcslashes(file_get_contents("compress.zlib://$gz"), "\0"), gzfile($gz));
}

echo "long lines\n";
file_put_contents($gz, gzencode(str_repeat('l', 20000) . "\nend"));
var_dump(array_map(strlen(...), gzfile($gz)));

echo "damaged\n";
$data = implode(range(1, 9000));
$raw = gzencode($data);
$bad = $raw;
$bad[-6] = $bad[-6] ^ "\1";
foreach (['checksum' => $bad, 'cut' => substr($raw, 0, 5000), 'garbage' => "\x1f\x8b\x08" . str_repeat('q', 99)] as $what => $bytes) {
    file_put_contents($gz, $bytes);
    $got = file_get_contents("compress.zlib://$gz");
    echo "$what ", strlen($got), ' ', json_encode(str_starts_with($data, $got)), "\n";
    $h = fopen("compress.zlib://$gz", 'r');
    var_dump(is_resource($h));
}

echo "bzip2: a, x and c read\n";
foreach (['a', 'x', 'c', 'w'] as $mode) {
    file_put_contents($gz, bzcompress('old'));
    $h = $mode === 'w' ? null : fopen("compress.bzip2://$gz", $mode);
    $h && var_dump(fread($h, 9), fwrite($h, 'zz'));
    @unlink($gz);
    $h = fopen("compress.bzip2://$gz", $mode);
    var_dump(is_resource($h));
    unset($h);
    clearstatcache();
    var_dump(file_exists($gz));
}
@unlink($gz);
