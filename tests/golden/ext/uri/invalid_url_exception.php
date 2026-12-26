<?php
// Uri\WhatWg\InvalidUrlException's constructor.
use Uri\WhatWg\{InvalidUrlException, UrlValidationError, UrlValidationErrorType};

$error = new UrlValidationError('ctx', UrlValidationErrorType::HostMissing, true);
var_dump($error);
$previous = new LogicException('previous');
foreach ([[], ['m'], ['', [$error], 3, $previous], ['m', [$error, $error]]] as $args) {
    $e = new InvalidUrlException(...$args);
    var_dump($e->getMessage(), count($e->errors), $e->getCode(), $e->getPrevious() === $previous);
}
$ref = [&$error];
foreach ([[1], ['a' => $error], [1 => $error], [$error, $previous], $ref, null] as $errors) {
    try {
        new InvalidUrlException('m', $errors);
        echo "made\n";
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
class Mine extends InvalidUrlException
{
    protected $message = 'mine';
    protected $code = 7;
}
foreach ([[], ['given', [], 0], ['x', [], 5]] as $args) {
    $e = new Mine(...$args);
    var_dump($e->getMessage(), $e->getCode(), $e->errors);
}
try {
    $error->__construct('x', UrlValidationErrorType::HostMissing, false);
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
