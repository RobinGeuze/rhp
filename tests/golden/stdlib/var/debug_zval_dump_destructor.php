<?php
// An object with a destructor, of user or of internal code, counts its
// holders like any other.
class D
{
    public function __destruct()
    {
        echo "destructed\n";
    }
}
$d = new D;
debug_zval_dump($d);
$l = [$d, &$d];
debug_zval_dump($l);
debug_zval_dump(new D);
unset($l, $d);
for ($i = 0; $i < 6; $i++) {
    $many[] = new D;
}
debug_zval_dump($many[3]);
$z = new ZipArchive;
ob_start();
debug_zval_dump($z);
echo strtok(ob_get_clean(), '{'), "\n";
