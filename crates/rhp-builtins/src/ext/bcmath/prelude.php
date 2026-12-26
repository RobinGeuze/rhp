namespace BcMath {
    final readonly class Number implements \Stringable {
        // The stub's @virtual properties, served by the object handlers.
        public string $value { get => __bcmath_number('value', $this); set(mixed $value) { __bcmath_number('set', $this, 'value'); } }
        public int $scale { get => __bcmath_number('scale', $this); set(mixed $value) { __bcmath_number('set', $this, 'scale'); } }
        // (the handlers have no slot for any other name, and no write makes one)
        public function __get($name) { return __bcmath_number('get', $this, $name); }
        public function __isset($name) { return false; }
        public function __set($name, $value) { __bcmath_number('create', $this, $name); }
        public function __construct($num) { __bcmath_number('__construct', $this, $num); }
        public function add($num, $scale = null) { return __bcmath_number('add', $this, $num, $scale); }
        public function sub($num, $scale = null) { return __bcmath_number('sub', $this, $num, $scale); }
        public function mul($num, $scale = null) { return __bcmath_number('mul', $this, $num, $scale); }
        public function div($num, $scale = null) { return __bcmath_number('div', $this, $num, $scale); }
        public function mod($num, $scale = null) { return __bcmath_number('mod', $this, $num, $scale); }
        public function divmod($num, $scale = null) { return __bcmath_number('divmod', $this, $num, $scale); }
        public function powmod($exponent, $modulus, $scale = null) { return __bcmath_number('powmod', $this, $exponent, $modulus, $scale); }
        public function pow($exponent, $scale = null) { return __bcmath_number('pow', $this, $exponent, $scale); }
        public function sqrt($scale = null) { return __bcmath_number('sqrt', $this, $scale); }
        public function floor() { return __bcmath_number('floor', $this); }
        public function ceil() { return __bcmath_number('ceil', $this); }
        // An omitted $mode stays out of the call: php makes no enum case for it.
        public function round($precision = 0, $mode = null) { return __bcmath_number('round', $this, ...func_get_args()); }
        public function compare($num, $scale = null) { return __bcmath_number('compare', $this, $num, $scale); }
        public function __toString(): string { return __bcmath_number('value', $this); }
        public function __serialize() { return ['value' => __bcmath_number('value', $this)]; }
        public function __unserialize($data) { __bcmath_number('__unserialize', $this, $data); }
    }
}
