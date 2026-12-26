<?php
print "STDIN:\n";
fclose(STDIN);
var_dump(@fopen('php://stdin', 'r'));
print "STDERR:\n";
fclose(STDERR);
var_dump(@fopen('php://stderr', 'a'));
print "STDOUT:\n";
fclose(STDOUT);
var_dump(@fopen('php://stdout', 'a'));
