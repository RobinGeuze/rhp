<?php
class A { protected(set) static int $x; }
class B extends A {
    private(set) static int $x;
}
