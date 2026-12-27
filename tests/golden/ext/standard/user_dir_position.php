<?php

// ftell() on a directory handle of a user wrapper: an entry counts as long
// as the system's paths may be, and going back does not reset it.
set_error_handler(function ($n, $m, $f, $l) { echo "[$l: $m]\n"; return true; });
class U {
    public $context; public $i = 0;
    function dir_opendir() { return true; }
    function dir_readdir() { return $this->i < 3 ? 'e' . $this->i++ : false; }
    function dir_rewinddir() { $this->i = 0; echo "rewind\n"; return true; }
    function dir_closedir() { echo "close\n"; }
}
stream_wrapper_register('udir', 'U');
$d = opendir('udir://');
$size = null;
$at = function ($what) use ($d, &$size) { echo json_encode($what), ' ', ftell($d) / ($size ?: 1), ' ', json_encode(feof($d)), "\n"; };
$at('open');
$e = readdir($d); $size = ftell($d); var_dump($size > 1000); $at($e);
$at(fseek($d, 0));
$at(readdir($d)); $at(fseek($d, 3)); $at(rewind($d));
rewinddir($d); $at('rewinddir');
while (($e = readdir($d)) !== false) $at($e);
$at($e);
var_dump(fwrite($d, 'x'));
closedir($d);
$d = opendir('.'); var_dump(fwrite($d, 'x'), fwrite($d, '')); closedir($d);
$d = opendir('glob://*'); var_dump(fwrite($d, 'x'));
