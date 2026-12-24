<?php
// Each handler installs the next one and throws.
function h($e) { set_exception_handler('h'); throw new Exception('again'); }
set_exception_handler('h');
throw new Exception('first');
