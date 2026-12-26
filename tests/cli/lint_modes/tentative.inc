<?php
// Checked against an internal parent, which php binds as it compiles.
class A extends ArrayObject { function offsetGet($k) {} #[ReturnTypeWillChange] function count() {} }
// Not bound before it runs.
class B implements Countable { function count() {} }
class C extends B { function count(): string { return ''; } }
