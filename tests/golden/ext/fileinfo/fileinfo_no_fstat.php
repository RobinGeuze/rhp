<?php
ob_start(fn($s) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $s));
// A stream without a stat is sniffed; a failed read is not a type.
class NoStat {
    public $context;
    private int $pos = 0;
    public static string $data = '';
    function stream_open(string $path, string $mode, int $options, ?string &$opened): bool { return true; }
    function stream_read(int $n): string {
        $s = substr(self::$data, $this->pos, $n);
        $this->pos += strlen($s);
        return $s;
    }
    function stream_eof(): bool { return $this->pos >= strlen(self::$data); }
    function stream_seek(int $o, int $w): bool { $this->pos = $o; return true; }
    function stream_tell(): int { return $this->pos; }
}
stream_wrapper_register('nostat', 'NoStat');
$f = new finfo(FILEINFO_MIME_TYPE);
foreach (["\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\1\0\0\0\1\x08\2\0\0\0", 'GIF89a', "plain text\n", "%PDF-1.4\n", ''] as $d) {
    NoStat::$data = $d;
    var_dump($f->file('nostat://x'));
    var_dump(mime_content_type('nostat://x'));
    $h = fopen('nostat://x', 'r');
    var_dump(mime_content_type($h));
}
// A directory's stream can be neither sniffed nor stated.
var_dump(mime_content_type(opendir(__DIR__)));
