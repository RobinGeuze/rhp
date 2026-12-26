<?php
ob_start(fn($s) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $s));
// WebP: the EXIF chunk, and files cut short.
function chunk(string $id, string $data): string { return $id . pack('V', strlen($data)) . $data . (strlen($data) & 1 ? "\0" : ''); }
function webp(string $chunks): string { return 'RIFF' . pack('V', 4 + strlen($chunks)) . 'WEBP' . $chunks; }
$tiff = "II*\0" . pack('V', 8) . pack('v', 2)
    . pack('vvVV', 0x0112, 3, 1, 6) . pack('vvVV', 0x010F, 2, 6, 38) . pack('V', 0) . "Maker\0";
$vp8x = chunk('VP8X', "\x08\0\0\0" . "\x09\0\0" . "\x04\0\0");
$cases = [
    'exif' => webp($vp8x . chunk('EXIF', $tiff)),
    'with prefix' => webp($vp8x . chunk('EXIF', "Exif\0\0" . $tiff)),
    'odd chunk before' => webp($vp8x . chunk('ICCP', 'abc') . chunk('EXIF', $tiff)),
    'no exif' => webp($vp8x . chunk('ICCP', 'abcd')),
    'exif too short' => webp($vp8x . chunk('EXIF', 'II')),
    'bad byte order' => webp($vp8x . chunk('EXIF', 'XX' . substr($tiff, 2))),
    'cut' => substr(webp($vp8x . chunk('EXIF', $tiff)), 0, 60),
    'size past the end' => webp($vp8x . 'EXIF' . pack('V', 0x7FFFFFFF) . $tiff),
    'size over int' => webp($vp8x . 'EXIF' . pack('V', 0xFFFFFFFF) . $tiff),
    'header only' => webp(''),
    'not webp' => 'RIFF' . pack('V', 4) . 'WAVE',
    'riff cut' => 'RIFF1234WE',
];
foreach ($cases as $name => $data) {
    echo "-- $name\n";
    $f = fopen('php://memory', 'w+');
    fwrite($f, $data);
    rewind($f);
    $r = exif_read_data($f, null, true);
    if ($r) {
        unset($r['FILE']['FileDateTime'], $r['FILE']['FileName']);
    }
    var_dump($r);
}
