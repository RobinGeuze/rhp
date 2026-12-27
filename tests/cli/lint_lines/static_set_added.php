<?php
class A { public static int $x; }
class B extends A {
    protected(set) static int $x;
}
