<?php
// The event blocks are taken with emalloc: past the hard limit php exits.
$c = new Io\Poll\Context(Io\Poll\Backend::Poll);
echo "waiting\n";
$c->wait(Time\Duration::fromSeconds(0), 2147483647);
echo "not reached\n";
