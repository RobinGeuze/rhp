<?php
class E extends Exception { function __toString(): string { throw new F('b'); } }
class F extends Exception { function __toString(): string { throw new E('c'); } }
set_exception_handler(function ($e) { throw $e; });
throw new E('a');
