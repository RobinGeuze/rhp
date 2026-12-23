<?php
// SplFileObject's line position: fgets(), next(), seek() and __toString()
// around the end of the file.
function mk($s) { $f = new SplTempFileObject; $f->fwrite($s); $f->rewind(); return $f; }
foreach (["a\nb\nc", "a\nb\nc\n", ''] as $text) {
    foreach ([0, SplFileObject::DROP_NEW_LINE, SplFileObject::READ_AHEAD, SplFileObject::READ_AHEAD | SplFileObject::SKIP_EMPTY | SplFileObject::DROP_NEW_LINE] as $fl) {
        echo '== ', json_encode($text), " $fl\n";
        $f = mk($text); $f->setFlags($fl);
        for ($i = 0; $i < 5; $i++) {
            try { echo json_encode([$f->key(), $f->fgets(), $f->key(), $f->eof()]), "\n"; } catch (RuntimeException $e) { echo $e->getMessage(), "\n"; }
        }
        $f->rewind();
        for ($i = 0; $i < 5; $i++) { echo json_encode([$f->key(), $f->current(), $f->valid(), (string) $f]), "\n"; $f->next(); }
        foreach ([0, 1, 2, 3, 9] as $l) { $f->seek($l); echo $l, ': ', json_encode([$f->key(), $f->current(), $f->fgets(), $f->key()]), "\n"; }
        foreach ($f as $k => $v) { echo json_encode([$k, $v]), "\n"; }
    }
}
class Up extends SplFileObject {
    public $ret = null;
    public function getCurrentLine(): string { return strtoupper(parent::getCurrentLine()); }
}
file_put_contents($n = tempnam(sys_get_temp_dir(), 'rhp'), "x\ny\n");
$u = new Up($n);
foreach ($u as $k => $v) { echo json_encode([$k, $v]), "\n"; }
unlink($n);
$raw = (new ReflectionClass('SplFileObject'))->newInstanceWithoutConstructor();
foreach (['rewind', 'eof', 'fgets', 'current', 'next', 'fflush', 'ftell', 'fgetc', 'fpassthru', 'fstat', '__toString', 'valid', 'key'] as $m) {
    try { var_dump((new ReflectionMethod('SplFileObject', $m))->invoke($raw)); } catch (Error $e) { echo "$m: ", $e->getMessage(), "\n"; }
}
