<?php
// Heredoc and nowdoc labels may start with any byte from 0x80.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
$ü = 'v'; $o = new stdClass; $o->ö = 'prop'; $a = ['é'=>'el'];
echo <<<ÉTÉ
 a $ü {$ü} $o->ö $a[é]
 ÉTÉx
ÉTÉ;
echo <<<"é"
  $ü
  é . "x\n";
echo <<<'ñ'
$ü
ñ;
echo "\n $ü {$ü} $o->ö $a[é] $";
echo b<<<ÿ
q
ÿ . 'x';
echo <<<Xé
Xéy
X
Xé;
