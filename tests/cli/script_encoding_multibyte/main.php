<?php
// zend.multibyte: zend.script_encoding takes a list of known encodings only.
foreach (['UTF-8', 'bogus', '', 'UTF-8,bogus', 'pass', 'auto'] as $list) {
    var_dump(ini_set('zend.script_encoding', $list), ini_get('zend.script_encoding'));
}
