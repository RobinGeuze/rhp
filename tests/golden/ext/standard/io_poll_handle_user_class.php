<?php
// Only php's own classes implement Io\Poll\Handle; an interface may extend it.
interface Pollable extends Io\Poll\Handle {}
var_dump(new ReflectionClass('StreamPollHandle')->implementsInterface('Io\Poll\Handle'));
var_dump(new ReflectionClass('Pollable')->isInterface());
ini_set('display_errors', '0');
register_shutdown_function(function () { echo error_get_last()['message'], "\n"; });
eval('class Mine implements Pollable {}');
echo "not reached\n";
