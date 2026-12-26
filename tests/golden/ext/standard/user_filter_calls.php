<?php
// The class of a user filter need not extend php_user_filter: what is missing
// or mistyped shows when the filter is made, or on its first call.
ob_start(fn ($s) => str_replace(__FILE__, 'F', $s));
class Nothing {}
class Typed { public array $filtername; public $params; }
class Hidden { private $filtername; public $params; }
class Secret { public $filtername; public $params; private function filter($in, $out, &$consumed, bool $closing): int { return PSFS_PASS_ON; } }
class Odd { public $filtername; public $params; function filter($in, $out, &$consumed, bool $closing) { while ($b = stream_bucket_make_writeable($in)) { stream_bucket_append($out, $b); } $consumed = new stdClass; return $this->params; } }
class Hungry extends php_user_filter { function filter($in, $out, &$consumed, bool $closing): int { return PSFS_FEED_ME; } }
#[AllowDynamicProperties]
class Loose { function filter($in, $out, &$consumed, bool $closing) { while ($b = stream_bucket_make_writeable($in)) { $consumed += $b->datalen; stream_bucket_append($out, $b); } var_dump(array_keys(get_object_vars($this))); return PSFS_PASS_ON; } }
foreach (['Nothing', 'Typed', 'Hidden', 'Secret', 'Odd', 'Hungry', 'Loose'] as $class) {
    stream_filter_register($class, $class);
    foreach ($class === 'Odd' ? [2, '2', 2.5, new stdClass, null] : [0] as $param) {
        echo "--- $class\n";
        $h = fopen('php://memory', 'w+');
        try {
            $f = stream_filter_append($h, $class, STREAM_FILTER_WRITE, $param);
            var_dump(fwrite($h, 'data'));
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        }
        try {
            var_dump(fclose($h));
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        }
        unset($f, $h);
    }
}
