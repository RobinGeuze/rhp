<?php
// php_fgetcsv reads another line only while a field is really enclosed.
error_reporting(E_ALL & ~E_DEPRECATED);
$texts = ["r\",y\nb\n", "a\"b\",y\n1,2\n", "\"a\"b,\"c\nd\",e\nf\n", "x,\"q\nr\",y\nz\n", " \"a\nb\" ,c\nd",
    "\"a\\\"\nb\",c\nd\n", "\"open\nto the\nend", "\"a\"\"\nb\"\nc\r\n\r\n\"d\r\ne\"\r\n", "a,b", "\n\"\n\"\n"];
foreach ($texts as $s) {
    foreach (['\\', ''] as $esc) {
        $t = new SplTempFileObject;
        $t->fwrite($s);
        $t->rewind();
        while (!$t->eof()) { echo json_encode($t->fgetcsv(',', '"', $esc)), $t->key(), ' '; }
        $t->setCsvControl(',', '"', $esc);
        foreach ([0, SplFileObject::DROP_NEW_LINE | SplFileObject::SKIP_EMPTY | SplFileObject::READ_AHEAD] as $f) {
            $t->setFlags(SplFileObject::READ_CSV | $f);
            foreach ($t as $k => $row) { echo $k, json_encode($row); }
            echo ' ';
        }
        echo "\n";
    }
}
