<?php
// Streams still open at the end close after user filters are gone: their
// filters can't make new ones.
class Again extends php_user_filter
{
    public function filter($in, $out, &$consumed, bool $closing): int
    {
        $s = fopen('php://memory', 'w+');
        var_dump(stream_filter_register('again', Again::class), stream_filter_append($s, 'again'));
        return PSFS_PASS_ON;
    }
}
var_dump(stream_filter_register('again', Again::class));
$s = fopen('php://memory', 'w+');
stream_filter_append($s, 'again');
echo "done\n";
