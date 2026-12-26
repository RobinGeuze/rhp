<?php
// registerNodeClass() takes class names as every class argument does
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
t(function() { $d = new DOMDocument; $d->registerNodeClass(new stdClass, 'x'); });
t(function() { $d = new DOMDocument; $d->registerNodeClass([], 'x'); });
t(function() { $d = new DOMDocument; $d->registerNodeClass(5, 'x'); });
t(function() { $d = new DOMDocument; $d->registerNodeClass('Nope', 'x'); });
t(function() { $d = new DOMDocument; $d->registerNodeClass('DOMElement', []); });
t(function() { $d = new DOMDocument; $d->registerNodeClass('DOMElement', 7); });
t(function() { $d = new DOMDocument; $d->registerNodeClass(null, null); });
t(function() { $d = new DOMDocument; return $d->registerNodeClass('DOMElement', null); });
t(function() { $d = new DOMDocument; $d->registerNodeClass('DOMElement', 'stdClass'); });
t(function() { $d = new DOMDocument; $d->registerNodeClass('stdClass', 'DOMElement'); });
t(function() { $d = new DOMDocument; $d->registerNodeClass('DOMElement', 'DOMText'); });
t(function() { $d = new DOMDocument; $d->registerNodeClass(new class { function __toString() { return 'DOMElement'; } }, new class { function __toString() { return 'DOMElement'; } }); return 1; });
t(function() { $d = Dom\HTMLDocument::createEmpty(); $d->registerNodeClass('DOMElement', 'DOMElement'); });
t(function() { $d = Dom\HTMLDocument::createEmpty(); $d->registerNodeClass(3, []); });
t(function() { $d = Dom\HTMLDocument::createEmpty(); $d->registerNodeClass('Dom\Document', 'Dom\HTMLDocument'); });
t(function() { $d = Dom\HTMLDocument::createEmpty(); $d->registerNodeClass('Dom\ParentNode', 'Dom\HTMLDocument'); });
