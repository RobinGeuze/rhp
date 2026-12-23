<?php
class T extends DateTime { public $k { get => 5; } public $z = 1; }
class Z extends DateTimeZone { public $k { get => 5; } public $z = 1; }
foreach ([new T('2020-01-01 UTC'), new Z('UTC')] as $o) { var_dump(get_object_vars($o)); echo json_encode($o), "\n"; }
