<?php
// By reference, an aggregate that answers itself is asked for its iterator
// once: an iterator cannot be used by reference.
class A implements IteratorAggregate { function getIterator(): Traversable { echo "getIterator\n"; return $this; } }
try { foreach (new A as &$v) { echo "element\n"; } } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
