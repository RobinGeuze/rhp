<?php
// Declines everything; its handlers stay for the script.
set_error_handler(function ($n, $m) { echo "error handler: $m\n"; });
set_exception_handler(function ($e) { echo "exception handler: ", $e->getMessage(), "\n"; });
register_shutdown_function(function () { echo "shutdown\n"; });
return false;
