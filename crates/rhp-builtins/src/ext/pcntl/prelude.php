namespace Pcntl {
    enum QosClass {
        case UserInteractive;
        case UserInitiated;
        case Default;
        case Utility;
        case Background;
    }
}
namespace {
    function pcntl_getqos_class(): Pcntl\QosClass {
        return match (__pcntl_qos(null)) {
            0x21 => Pcntl\QosClass::UserInteractive,
            0x19 => Pcntl\QosClass::UserInitiated,
            0x11 => Pcntl\QosClass::Utility,
            0x09 => Pcntl\QosClass::Background,
            default => Pcntl\QosClass::Default,
        };
    }
    function pcntl_setqos_class(Pcntl\QosClass $qos_class = Pcntl\QosClass::Default): void {
        $r = __pcntl_qos(match ($qos_class) {
            Pcntl\QosClass::UserInteractive => 0x21,
            Pcntl\QosClass::UserInitiated => 0x19,
            Pcntl\QosClass::Default => 0x15,
            Pcntl\QosClass::Utility => 0x11,
            Pcntl\QosClass::Background => 0x09,
        });
        if ($r === false) { throw new Error('pcntl_setqos_class failed'); }
    }
}
