<?php
// exit() is a call: it may be the base of a write.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
if (0) { (exit())[0] = 1; }
if (0) { [&$q] = exit(); }
echo "k\n";
