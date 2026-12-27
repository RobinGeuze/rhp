<?php
// An out-of-memory error that comes up in a built-in method is raised as
// the call returns, with the method on the trace.
ini_set("memory_limit", "20M");
function f() { (new SplFileObject(__FILE__))->fread(25000000); }
f();
