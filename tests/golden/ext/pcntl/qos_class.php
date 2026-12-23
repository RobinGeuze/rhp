<?php
// Pcntl\QosClass, which only macOS has.
if (!function_exists('pcntl_setqos_class')) {
    exit("ok\n");
}
$seen = [];
foreach (Pcntl\QosClass::cases() as $c) {
    pcntl_setqos_class($c);
    if (pcntl_getqos_class() !== $c) {
        echo 'bad ', $c->name, "\n";
    }
    $seen[] = $c->name;
}
pcntl_setqos_class();
if (pcntl_getqos_class() !== Pcntl\QosClass::Default || $seen !== ['UserInteractive', 'UserInitiated', 'Default', 'Utility', 'Background']) {
    echo "bad cases\n";
}
try {
    pcntl_setqos_class(1);
} catch (TypeError $e) {
    if ($e->getMessage() !== 'pcntl_setqos_class(): Argument #1 ($qos_class) must be of type Pcntl\QosClass, int given') {
        echo $e->getMessage(), "\n";
    }
}
echo "ok\n";
