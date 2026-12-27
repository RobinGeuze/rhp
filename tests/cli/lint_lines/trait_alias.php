<?php
class T {
  use A,
   B {
    foo as abstract;
  }
}
