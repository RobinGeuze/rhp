<?php
// A class can't redeclare a typed built-in constant without its type.
class Untyped extends ArrayObject { const STD_PROP_LIST = 5; }
