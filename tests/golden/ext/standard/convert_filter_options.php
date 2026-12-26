<?php
// The conversions of the convert.* filters' options, and which properties of
// an object the compression filters read.
set_error_handler(function ($n, $m) { echo "  E$n: $m\n"; return true; });
class Str { function __toString() { return "\n"; } }
class Bad { function __toString() { throw new Exception('no string'); } }
class Hidden { protected $work = 999; private $blocks = 77; protected $level = 99; public $window = 15; protected $small = NAN; }
$values = [NAN, INF, 1e30, 8.5, '12', 'x', [], [1], null, true, -3, new Str, new Bad, new stdClass];
$try = function (string $filter, $params) {
    $h = fopen('php://memory', 'w+');
    try {
        $x = stream_filter_append($h, $filter, STREAM_FILTER_WRITE, $params);
        var_dump(is_resource($x));
        fwrite($h, str_repeat("a=b\xe9 ", 6));
        if ($x) stream_filter_remove($x);
    } catch (Throwable $e) {
        do { echo '  ', get_class($e), ': ', $e->getMessage(), "\n"; } while ($e = $e->getPrevious());
    }
    rewind($h);
    echo '  ', bin2hex(stream_get_contents($h)), "\n";
};
foreach (['convert.base64-encode', 'convert.quoted-printable-encode', 'convert.quoted-printable-decode'] as $filter) {
    foreach (['line-length', 'line-break-chars', 'binary', 'write_seek_mode'] as $option) {
        foreach ($values as $i => $v) {
            echo "$filter $option $i\n";
            $try($filter, $option === 'line-break-chars' ? ['line-length' => 9, $option => $v] : [$option => $v]);
        }
    }
}
$try('convert.base64-encode', ['line-length' => new stdClass, 'line-break-chars' => new stdClass]);
foreach (['bzip2.compress', 'bzip2.decompress', 'zlib.deflate', 'zlib.inflate'] as $filter) {
    $h = fopen('php://memory', 'w+');
    echo "$filter "; var_dump(is_resource(stream_filter_append($h, $filter, STREAM_FILTER_READ, new Hidden)));
}
