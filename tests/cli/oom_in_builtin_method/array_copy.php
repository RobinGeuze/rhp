<?php
ini_set('memory_limit', '8M');
class C { function run($a) { $keep = []; while (true) { $keep[] = $a->getArrayCopy(); $keep[count($keep)-1][] = 1; } } }
(new C)->run(new ArrayObject(range(1, 20000)));
