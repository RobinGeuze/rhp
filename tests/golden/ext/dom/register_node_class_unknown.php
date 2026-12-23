<?php
// The class argument may be null, and its error says so.
foreach ([new DOMDocument(), Dom\HTMLDocument::createEmpty()] as $doc) {
    $base = $doc instanceof DOMDocument ? 'DOMElement' : 'Dom\Element';
    foreach ([[$base, 'nope'], ['nope', null], [$base, 'stdClass'], [$base, null]] as $args) {
        try {
            var_dump($doc->registerNodeClass(...$args));
        } catch (Error $e) {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        }
    }
}
