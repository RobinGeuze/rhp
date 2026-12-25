<?php
// What the image writers call a target of the wrong type.
$im = imagecreatetruecolor(2, 2);
foreach (['imagegd', 'imagegd2', 'imagepng', 'imagejpeg', 'imagewbmp', 'imagexbm', 'imagebmp'] as $f) {
    foreach ([[], new stdClass, true] as $to) {
        if ($to === true && ($f === 'imagegd' || $f === 'imagegd2')) {
            continue;
        }
        try {
            $f($im, $to === true ? "a\0b" : $to);
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        }
    }
}
