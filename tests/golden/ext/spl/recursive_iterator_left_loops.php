<?php
// The iterator a foreach made of a RecursiveIteratorIterator puts it back to
// the outermost level when it goes; hooks that throw leave it usable.
$mk = fn($c = 'RecursiveIteratorIterator') => new $c(new RecursiveArrayIterator([1, [2, [3, 4]], 5]));
class R extends RecursiveIteratorIterator {
    function beginIteration(): void { echo "begin "; }
    function endIteration(): void { echo "end "; }
    function endChildren(): void { echo "endChildren "; }
}
echo "-- break\n";
$i = $mk();
foreach ($i as $v) { if ($v === 3) { break; } }
var_dump($i->getDepth(), $i->key(), $i->valid(), $i->current());
$i->next();
var_dump($i->current(), $i->getDepth());
echo "-- return\n";
$i = $mk();
(function () use ($i) { foreach ($i as $v) { if ($v === 3) { return; } } })();
var_dump($i->getDepth(), $i->current());
echo "-- hooks\n";
$i = $mk('R');
foreach ($i as $v) { if ($v === 3) { break; } }
var_dump($i->getDepth());
foreach ($i as $v) { echo $v, ' '; }
echo "\n-- exception\n";
$i = $mk('R');
try { foreach ($i as $v) { if ($v === 3) { throw new Exception('x'); } } } catch (Exception) {}
var_dump($i->getDepth());
echo "-- a generator that goes\n";
$i = $mk();
$g = (function () use ($i) { yield from $i; })();
foreach ($g as $v) { if ($v === 3) { break; } }
var_dump($i->getDepth());
unset($g);
var_dump($i->getDepth());
$g = (function () use ($i) { foreach ($i as $v) { yield $v; } })();
foreach ($g as $v) { if ($v === 3) { break; } }
var_dump($i->getDepth());
unset($g);
var_dump($i->getDepth());

echo "-- valid() throws\n";
class V extends RecursiveArrayIterator {
    static $n = 0;
    function valid(): bool { if (++self::$n === 2) { throw new Exception('valid'); } return parent::valid(); }
}
$i = new R(new V([1, 2]));
try { foreach ($i as $v) { echo $v; } } catch (Exception $e) { echo $e->getMessage(), "\n"; }
foreach ($i as $v) { echo $v, ' '; }

echo "\n-- endChildren() throws in rewind()\n";
class T extends R {
    public $throw = false;
    function endChildren(): void { echo "endChildren "; if ($this->throw) { throw new Exception('endChildren'); } }
}
$i = $mk('T');
$i->rewind(); $i->next(); $i->next();
var_dump($i->getDepth());
$i->throw = true;
try { $i->rewind(); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
var_dump($i->getDepth());
