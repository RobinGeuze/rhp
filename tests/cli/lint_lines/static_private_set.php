<?php
class A { private(set) static int $x; }
class B extends A {
    public static int $x;
}
