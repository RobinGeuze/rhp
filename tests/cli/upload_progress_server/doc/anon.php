<?php
throw new class('thrown') extends Exception {
    public function __toString(): string { return "a\0b"; }
};
