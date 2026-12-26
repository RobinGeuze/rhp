<?php
// A handler that threw is not called again, and is unset afterwards.
ob_start(fn($s) => str_replace(__DIR__ . '/', '', $s), 1);
set_exception_handler(function($e){ echo "H0 ",$e->getMessage(),"\n"; });
set_exception_handler(function($e){ echo "XH ",$e->getMessage(),"\n"; throw new Exception('again'); });
register_shutdown_function(function(){ echo "SD\n"; var_dump(get_exception_handler()); restore_exception_handler(); var_dump(is_object(get_exception_handler())); throw new Exception('insd'); });
register_shutdown_function(function(){ echo "SD2\n"; set_exception_handler(null); restore_exception_handler(); restore_exception_handler(); throw new Exception('insd2'); });
throw new Exception('one');
