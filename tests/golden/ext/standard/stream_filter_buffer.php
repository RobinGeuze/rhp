<?php
// php's read buffer under filters that come, go and write between reads, and
// a filter that uses its own stream.
$f = sys_get_temp_dir() . '/rhp_filter_buffer_' . getmypid();
class Pass extends php_user_filter {
    function filter($in, $out, &$consumed, bool $closing): int {
        echo "filter ", (int) $closing, "\n";
        $n = 0;
        while ($b = stream_bucket_make_writeable($in)) { $n++; $consumed += $b->datalen; stream_bucket_append($out, $b); }
        return $n ? PSFS_PASS_ON : PSFS_FEED_ME;
    }
}
class Inner extends php_user_filter {
    static $todo = [];
    function filter($in, $out, &$consumed, bool $closing): int {
        while ($b = stream_bucket_make_writeable($in)) { $consumed += $b->datalen; $b->data = "<$b->data>"; stream_bucket_append($out, $b); }
        if ($do = array_shift(self::$todo)) $do($this->stream);
        return PSFS_PASS_ON;
    }
    function seek(int $offset, int $whence, int $chain): bool {
        echo "seek $offset $whence $chain\n";
        if ($do = array_shift(self::$todo)) $do($this->stream);
        return true;
    }
}
class Ret extends php_user_filter {
    function filter($in, $out, &$consumed, bool $closing): int {
        while ($b = stream_bucket_make_writeable($in)) { $consumed += $b->datalen; stream_bucket_append($out, $b); }
        if ($this->params[1] !== null) $consumed = $this->params[1];
        return $this->params[0];
    }
}
stream_filter_register('pass', 'Pass'); stream_filter_register('inner', 'Inner'); stream_filter_register('ret', 'Ret');
$R = STREAM_FILTER_READ; $W = STREAM_FILTER_WRITE;
$tests = [
    'write filter, read, prepend' => function ($h) use ($R, $W) { stream_filter_append($h, 'string.rot13', $W); fgets($h); stream_filter_prepend($h, 'string.toupper', $R); var_dump(stream_get_contents($h)); },
    'write filter, read, append' => function ($h) use ($R, $W) { stream_filter_append($h, 'string.rot13', $W); fgets($h); stream_filter_append($h, 'pass', $R); echo "appended\n"; var_dump(stream_get_contents($h)); },
    'write filter, eof, append' => function ($h) use ($R, $W) { stream_filter_append($h, 'string.rot13', $W); stream_get_contents($h); stream_filter_append($h, 'zlib.deflate', $R); var_dump(stream_get_contents($h)); },
    'read filter removed, read, prepend' => function ($h) use ($R) { stream_filter_remove(stream_filter_append($h, 'string.rot13', $R)); fgets($h); stream_filter_prepend($h, 'string.toupper', $R); var_dump(stream_get_contents($h)); },
    'flush of a removed write filter' => function ($h) use ($W) { $x = stream_filter_append($h, 'zlib.deflate', $W); fgets($h); fwrite($h, 'abc'); stream_filter_remove($x); var_dump(ftell($h), fgets($h)); },
    'write between reads' => function ($h) { stream_filter_append($h, 'string.toupper'); var_dump(fread($h, 3), fwrite($h, 'xy'), feof($h), fread($h, 10), feof($h)); },
    'read past the end' => function ($h) use ($R) { stream_filter_append($h, 'string.rot13', $R); fseek($h, 50); var_dump(ftell($h), fread($h, 3)); },
    'seek before the start' => function ($h) use ($R) { stream_filter_append($h, 'string.rot13', $R); fread($h, 5); var_dump(fseek($h, -8, SEEK_CUR), ftell($h), fseek($h, -100, SEEK_END), ftell($h), rewind($h), fread($h, 3)); },
    'eof and a shorter read' => function ($h) use ($R) { $x = stream_filter_append($h, 'string.toupper', $R); stream_get_contents($h); var_dump(feof($h)); fwrite($h, 'more'); stream_filter_remove($x); var_dump(feof($h)); rewind($h); var_dump(fread($h, 4), feof($h)); },
    'write in filter()' => function ($h) use ($W) { Inner::$todo = [fn ($s) => fwrite($s, 'log')]; stream_filter_append($h, 'inner', $W); var_dump(fwrite($h, 'abc')); },
    'read in filter()' => function ($h) use ($R) { Inner::$todo = [function ($s) { var_dump(fread($s, 4)); }]; stream_filter_append($h, 'inner', $R); stream_set_chunk_size($h, 10); var_dump(fread($h, 20), fread($h, 20)); },
    'seek in seek()' => function ($h) use ($R) { Inner::$todo = [null, fn ($s) => var_dump(fseek($s, 2))]; stream_filter_append($h, 'inner', $R); fread($h, 1); var_dump(fseek($h, 1), ftell($h)); },
    'prepend in filter()' => function ($h) use ($W) { Inner::$todo = [fn ($s) => stream_filter_prepend($s, 'string.toupper', STREAM_FILTER_WRITE)]; stream_filter_append($h, 'inner', $W); stream_filter_append($h, 'convert.base64-encode', $W); fwrite($h, 'abc'); fwrite($h, 'abc'); },
    'append in filter()' => function ($h) use ($W) { Inner::$todo = [fn ($s) => stream_filter_append($s, 'string.toupper', STREAM_FILTER_WRITE)]; stream_filter_append($h, 'inner', $W); fwrite($h, 'abc'); },
    'other statuses, write' => function ($h) use ($W) { foreach ([[3, null], [-1, null], [PHP_INT_MAX, null], [PSFS_PASS_ON, -5], [PSFS_FEED_ME, -1]] as $p) { $x = stream_filter_append($h, 'ret', $W, $p); var_dump(fwrite($h, 'abc')); stream_filter_remove($x); } },
    'other statuses, read' => function ($h) use ($R) { stream_filter_append($h, 'ret', $R, [3, null]); var_dump(fread($h, 5), feof($h)); },
];
foreach ($tests as $name => $test) {
    foreach (['file', 'temp', 'memory'] as $kind) {
        echo "-- $name, $kind\n";
        file_put_contents($f, "line one\nline two\nline three\n");
        if ($kind === 'file') { $h = fopen($f, 'r+'); } else { $h = fopen("php://$kind", 'w+'); fwrite($h, file_get_contents($f)); rewind($h); }
        $test($h);
        if ($kind === 'file') { fclose($h); echo strlen($s = file_get_contents($f)), ' ', bin2hex($s), "\n"; }
    }
}
unlink($f);
