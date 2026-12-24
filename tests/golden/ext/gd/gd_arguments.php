<?php
ob_start(fn($s) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $s));
// Values of array arguments, and the palette method.
function t(callable $f): void {
    try {
        $r = $f();
        var_dump($r instanceof GdImage ? [imagesx($r), imagesy($r)] : $r);
    } catch (Throwable $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
}
$im = imagecreatetruecolor(4, 4);
foreach ([[], [1.5], ['7'], ['7x'], ['x'], [[]], [null, true], [2 ** 31], [-2 ** 31], [STDIN]] as $a) {
    t(fn() => imagesetstyle($im, $a));
    t(fn() => imagefilter($im, IMG_FILTER_SCATTER, 0, 1, $a));
    t(fn() => imagecrop($im, ['x' => 0, 'y' => 0, 'width' => 2, 'height' => $a[0] ?? 1]));
}
t(fn() => imagecrop($im, ['x' => 1]));
t(fn() => imagecrop($im, ['x' => 'a']));
t(fn() => imagefilter());
t(fn() => imagefilter($im));
t(fn() => imagefilter($im, IMG_FILTER_NEGATE, 1, 2, 3, 4, 5, 6));
t(fn() => imagefilter($im, IMG_FILTER_BRIGHTNESS));
t(fn() => imagefilter($im, 99, 1, 2, 3, 4, 5));
foreach ([IMG_AFFINE_TRANSLATE, IMG_AFFINE_SCALE, IMG_AFFINE_ROTATE, IMG_AFFINE_SHEAR_VERTICAL, 9] as $type) {
    foreach ([['x' => 1, 'y' => '2'], ['x' => 1], 0, '0', '5 apples', 1e400, new ArrayObject] as $o) {
        t(fn() => imageaffinematrixget($type, $o));
    }
}
t(fn() => imageaffine($im, [1, 0, 0, 1, 0, 0], ['x' => 0, 'y' => '0', 'width' => 2.5, 'height' => 'a']));
// A truecolor image written as GIF, and converted: the same colours.
$im = imagecreatetruecolor(16, 16);
for ($i = 0; $i < 256; $i++) {
    imagesetpixel($im, $i % 16, intdiv($i, 16), $i * 65793 ^ $i << 9);
}
ob_start();
imagegif($im);
$gif = imagecreatefromstring(ob_get_clean());
var_dump(imagecolorstotal($gif), md5(serialize(array_map(fn($i) => imagecolorsforindex($gif, $i), range(0, imagecolorstotal($gif) - 1)))));
var_dump(imagetruecolortopalette($im, false, 16), imagecolorstotal($im));
echo implode(' ', array_map(fn($i) => implode(',', imagecolorsforindex($im, $i)), range(0, imagecolorstotal($im) - 1))), "\n";
// $font is GdFont|int.
foreach ([null, 1.5, '3', 'x', true, new ArrayObject] as $font) {
    t(fn() => imagefontwidth($font));
    t(fn() => imagestring($im, $font, 0, 0, 'a', 1));
}
