<?php
// When the object a call returned goes: echo, print, switch, case, match, instanceof.
class D{ function __construct(public $n){} function __destruct(){ echo "~{$this->n}"; } function __toString(){ return $this->n; } static function s($n){ return new D($n); } } function mk($n){ return new D($n); }
echo mk('a'); echo "|"; echo D::s('b'); echo "|"; $o='mk'; echo $o('c'); echo "|"; echo call_user_func('mk','d'); echo "|"; switch(mk('e')){ case 'x': break; default: echo 'def'; } echo "|"; switch(mk('f')){ case 'f': echo 'hit'; } echo "|"; switch(D::s('g')){ case 'g': echo 'hit'; } echo "|\n";

print mk('h'); echo '|'; switch (mk('i')) { case mk('j'): echo 'no'; break; case mk('i'): echo 'hit'; } echo '|';
echo match (true) { mk('k') instanceof E => 'no', mk('l') instanceof D => 'yes' }, "|\n";
