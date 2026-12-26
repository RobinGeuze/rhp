<?php
// Bytes between a JPEG's markers are passed over, however many there are and
// from whatever stream.
$file = sys_get_temp_dir() . '/rhp_extraneous_' . getmypid() . '.jpg';
register_shutdown_function(fn() => unlink($file));
set_error_handler(function ($n, $m) { echo "  [$n] $m\n"; return true; });
$segment = fn($marker, $data) => "\xff" . chr($marker) . pack('n', strlen($data) + 2) . $data;
foreach ([0, 1, 63, 64, 65, 8191, 8192, 8193, 20000] as $n) {
    foreach (["\xff", "\xff\xff\xff"] as $fill) {
        $jpeg = "\xff\xd8" . $segment(0xe0, "JFIF\0") . str_repeat('x', $n) . $fill . "\xe1" . pack('n', 7) . 'EXIF1'
            . str_repeat('y', $n % 97) . $segment(0xc0, "\x08\0\x10\0\x20\x03") . "\xff\xd9";
        file_put_contents($file, $jpeg);
        echo $n, ' ', strlen($fill), "\n";
        $a = getimagesize($file, $info);
        echo json_encode([$a, $info]), "\n";
        var_dump($a === getimagesizefromstring($jpeg), $a === getimagesize('data:image/jpeg;base64,' . base64_encode($jpeg)));
    }
}
