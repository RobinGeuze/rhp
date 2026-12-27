<?php
// ZipArchive's dtor_obj gives the archive up right after __destruct, also when
// that kept the object, threw, or the object is still referenced at the end.
function strip_dir($s) { return str_replace(__DIR__ . '/', '', $s); }
ob_start('strip_dir');
class Z extends ZipArchive {
    public $keep = true;
    function __construct(public string $n, public string $file) {
        $this->open($file, ZipArchive::CREATE | ZipArchive::OVERWRITE);
        $this->addFromString('a', 'b');
        $this->registerCancelCallback(static function () use ($n) {
            static $called = false;
            if (!$called) echo "cancel $n\n";
            $called = true;
            return 0;
        });
    }
    function __destruct() {
        echo "destruct {$this->n} {$this->numFiles}\n";
        if ($this->n === 'throws') throw new Exception('e');
        if ($this->keep) $GLOBALS[$this->n] = $this;
    }
}
$dir = sys_get_temp_dir();
$file = tempnam($dir, 'zip');
$z = new Z('kept', $file); $z = null;
echo "kept: "; var_dump($kept->numFiles, $kept->status);
try { $kept->close(); } catch (Error $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
$kept = null; echo "gone\n";
$z = new Z('throws', $file);
try { $z = null; } catch (Exception $e) { echo 'caught ', $e->getMessage(), "\n"; }
$p = new ZipArchive; $p->open($file); echo $p->numFiles, "\n"; $p->close();
class After { function __destruct() { global $end; echo "after: "; var_dump($end->numFiles); } }
$end = new Z('end', $file); $end->keep = false; $end2 = $end;
$after = new After; $after2 = $after;
register_shutdown_function(function () use ($file) { echo "shutdown\n"; });
/* The file goes last. */
class L { public $f; function __destruct() { unlink($this->f); echo "unlinked\n"; } }
$l = new L; $l->f = $file; $l2 = $l;
