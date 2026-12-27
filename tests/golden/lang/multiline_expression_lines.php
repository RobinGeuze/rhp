<?php
// Lines of __toString() frames in expressions over several lines.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class S { function __toString(): string { debug_print_backtrace(); return "s"; } }
$r = sprintf("%s\n",
  new S);
$r = "a" .
  new S;
$q = new S;
$r = "a $q
 $q";
$r = sprintf("%s\n %s",
  $q,

  $q);
echo sprintf("%s",
  $q
  );
