
class ReflectionException extends Exception {}

#[Attribute(Attribute::TARGET_CLASS)]
final class Attribute {
    const TARGET_CLASS = 1;
    const TARGET_FUNCTION = 2;
    const TARGET_METHOD = 4;
    const TARGET_PROPERTY = 8;
    const TARGET_CLASS_CONSTANT = 16;
    const TARGET_PARAMETER = 32;
    const TARGET_CONSTANT = 64;
    const TARGET_ALL = 127;
    const IS_REPEATABLE = 128;
    public int $flags;
    public function __construct(int $flags = Attribute::TARGET_ALL) { $this->flags = $flags; }
}
#[Attribute(Attribute::TARGET_METHOD)]
final class ReturnTypeWillChange { public function __construct() {} }
#[Attribute(Attribute::TARGET_CLASS)]
final class AllowDynamicProperties { public function __construct() {} }
#[Attribute(Attribute::TARGET_PARAMETER)]
final class SensitiveParameter { public function __construct() {} }
#[Attribute(Attribute::TARGET_METHOD|Attribute::TARGET_PROPERTY|Attribute::TARGET_CLASS_CONSTANT)]
final class Override { public function __construct() {} }
#[Attribute(Attribute::TARGET_METHOD|Attribute::TARGET_FUNCTION|Attribute::TARGET_CLASS_CONSTANT|Attribute::TARGET_CONSTANT|Attribute::TARGET_CLASS)]
final class Deprecated {
    public readonly ?string $message;
    public readonly ?string $since;
    public function __construct(?string $message = null, ?string $since = null) { $this->message = $message; $this->since = $since; }
}
#[Attribute(Attribute::TARGET_METHOD|Attribute::TARGET_FUNCTION)]
final class NoDiscard {
    public readonly ?string $message;
    public function __construct(?string $message = null) { $this->message = $message; }
}
#[Attribute(Attribute::TARGET_ALL)]
final class DelayedTargetValidation {}

final class SensitiveParameterValue {
    private readonly mixed $value;
    public function __construct(mixed $value) { $this->value = $value; }
    public function getValue(): mixed { return $this->value; }
    public function __debugInfo(): array { return []; }
}

class Reflection {
    public static function getModifierNames(int $modifiers): array {
        $r = [];
        if ($modifiers & 64) { $r[] = 'abstract'; }
        if ($modifiers & 32) { $r[] = 'final'; }
        if ($modifiers & 512) { $r[] = 'virtual'; }
        if ($modifiers & 1) { $r[] = 'public'; } elseif ($modifiers & 4) { $r[] = 'private'; } elseif ($modifiers & 2) { $r[] = 'protected'; }
        if ($modifiers & 2048) { $r[] = 'protected(set)'; } elseif ($modifiers & 4096) { $r[] = 'private(set)'; }
        if ($modifiers & 16) { $r[] = 'static'; }
        if ($modifiers & (128 | 65536)) { $r[] = 'readonly'; }
        return $r;
    }
    // #[\Deprecated] marks a function, method, class constant or enum case
    // ZEND_ACC_DEPRECATED.
    public static function __deprecated($descs) {
        foreach ($descs as $d) { if (strcasecmp($d[0], 'Deprecated') === 0) { return true; } }
        return false;
    }
    // The #[\Deprecated] of an internal function or constant, whose
    // arguments are in the engine's tables instead of an attribute's AST.
    public static function __internal($args, $target) {
        return $args ? [['Deprecated', $target, false, ['internal', $args], null]] : [];
    }
    public static function __attrs($descs, $name, $flags, $who) {
        if ($flags & ~2) {
            throw new ValueError($who . '::getAttributes(): Argument #2 ($flags) must be a valid attribute filter flag');
        }
        $base = null;
        if ($name !== null && ($flags & 2)) {
            $base = __reflect('class', $name, true);
            if ($base === null) { throw new Error('Class "' . $name . '" not found'); }
            $base = $base['name'];
            $name = null;
        }
        $out = [];
        foreach ($descs as $d) {
            if ($name !== null) {
                if (strtolower($name) !== strtolower($d[0])) { continue; }
            } elseif ($base !== null) {
                $c = __reflect('class', $d[0], true);
                if ($c === null || !__reflect('is_a', $c['name'], $base)) { continue; }
            }
            $out[] = ReflectionAttribute::__of($d, $descs);
        }
        return $out;
    }
    public static function __fmt($v) {
        if ($v === null) { return 'NULL'; }
        if (is_bool($v)) { return $v ? 'true' : 'false'; }
        if (is_string($v)) { return "'" . self::__esc($v) . "'"; }
        if (is_float($v)) {
            // smart_str_append_double with zero_frac
            $s = (string) $v;
            return is_finite($v) && strpbrk($s, '.') === false ? $s . '.0' : $s;
        }
        if (is_array($v)) {
            $list = array_is_list($v);
            $p = [];
            foreach ($v as $k => $x) { $p[] = ($list ? '' : (is_int($k) ? $k : "'" . self::__esc($k) . "'") . ' => ') . self::__fmt($x); }
            return '[' . implode(', ', $p) . ']';
        }
        if ($v instanceof UnitEnum) { return get_class($v) . '::' . $v->name; }
        if (is_object($v)) { return 'object(' . get_class($v) . ')'; }
        return (string) $v;
    }
    // smart_str_append_escaped: control bytes, `\\` and bytes above 126.
    public static function __esc(string $s): string {
        $o = '';
        for ($i = 0, $n = strlen($s); $i < $n; $i++) {
            $b = ord($s[$i]);
            if ($b >= 32 && $b !== 92 && $b <= 126) { $o .= $s[$i]; continue; }
            $o .= match ($b) { 10 => '\n', 13 => '\r', 9 => '\t', 12 => '\f', 11 => '\v', 92 => '\\\\', 27 => '\e', default => sprintf('\x%02X', $b) };
        }
        return $o;
    }
    // zend_reflection_class_factory: an enum gets a ReflectionEnum.
    public static function __class($n) { return enum_exists($n, false) ? new ReflectionEnum($n) : new ReflectionClass($n); }
    public static function __type($t) {
        if ($t === null) { return null; }
        if ($t['kind'] === 'named') { return ReflectionNamedType::__of($t); }
        if ($t['kind'] === 'union') { return ReflectionUnionType::__of($t); }
        return ReflectionIntersectionType::__of($t);
    }
    // zend_type_to_string, which __toString() of a parameter, return,
    // property or constant prints: a lone `iterable` is Traversable|array.
    public static function __tstr($t) {
        if ($t['kind'] === 'named' && $t['name'] === 'iterable') { return 'Traversable|array' . ($t['nullable'] ? '|null' : ''); }
        return (string) self::__type($t);
    }
    // php's texts are made without objects: those of `$list` are freed last
    // first, which leaves the free object handles as they were.
    public static function __free(array &$list): void { while ($list) { array_pop($list); } }
    public static function __fn($loc) {
        if (!is_array($loc)) { return new ReflectionFunction($loc); }
        // (a property hook, `$prop::get`, is in no function table)
        if ($loc[1][0] === '$') { return ReflectionMethod::__hook($loc[0], substr($loc[1], 1, -5), substr($loc[1], -3)); }
        return new ReflectionMethod($loc[0], $loc[1]);
    }
}

interface Reflector extends Stringable {}

abstract class ReflectionType implements Stringable {
    private function __clone(): void { throw new ReflectionException('Cannot clone object using __clone()'); }
    protected $__t;
    // No constructor in php: Reflection makes them.
    public static function __of($t) { $o = new static; $o->__t = $t; return $o; }
    public function allowsNull(): bool { return $this->__t['nullable']; }
    public function __toString(): string {
        $t = $this->__t;
        if ($t['kind'] === 'named') {
            $n = $t['name'];
            return ($t['nullable'] && $n !== 'null' && $n !== 'mixed' ? '?' : '') . $n;
        }
        $p = [];
        if ($t['kind'] === 'union') {
            foreach ($t['types'] as $x) {
                $s = (string) Reflection::__type($x);
                $p[] = $x['kind'] === 'intersection' ? '(' . $s . ')' : $s;
            }
            return implode('|', $p);
        }
        foreach ($t['types'] as $x) { $p[] = $x['name']; }
        return implode('&', $p);
    }
}

class ReflectionNamedType extends ReflectionType {
    public function getName(): string { return $this->__t['name']; }
    public function isBuiltin(): bool { return $this->__t['builtin']; }
}

class ReflectionUnionType extends ReflectionType {
    public function getTypes(): array { $o = []; foreach ($this->__t['types'] as $t) { $o[] = Reflection::__type($t); } return $o; }
}

class ReflectionIntersectionType extends ReflectionType {
    public function getTypes(): array { $o = []; foreach ($this->__t['types'] as $t) { $o[] = Reflection::__type($t); } return $o; }
}

class ReflectionAttribute implements Reflector {
    private function __clone(): void { throw new ReflectionException('Cannot clone object using __clone()'); }
    const IS_INSTANCEOF = 2;
    public string $name;
    private $__d; private $__all;
    private function __construct() { throw new ReflectionException('Cannot directly instantiate ReflectionAttribute'); }
    public static function __of($d, $all) { $o = __reflect_new_instance_noctor(static::class); $o->__d = $d; $o->__all = $all; $o->name = $d[0]; return $o; }
    public function getName(): string { return $this->__d[0]; }
    public function inNamespace(): bool { return str_contains($this->__d[0], '\\'); }
    public function getNamespaceName(): string { $n = $this->__d[0]; $p = strrpos($n, '\\'); return $p === false ? '' : substr($n, 0, $p); }
    public function getShortName(): string { $n = $this->__d[0]; $p = strrpos($n, '\\'); return $p === false ? $n : substr($n, $p + 1); }
    public function getTarget(): int { return $this->__d[1]; }
    public function isRepeated(): bool { return $this->__d[2]; }
    public function getArguments(): array { return $this->__d[3][0] === 'internal' ? $this->__d[3][1] : __reflect('attr_args', $this->__d[3]); }
    public function newInstance(): object {
        $cls = $this->__d[0];
        $c = __reflect('class', $cls, true);
        if ($c === null) { throw new Error('Attribute class "' . $cls . '" not found'); }
        $flags = null;
        foreach ($c['attrs'] as $a) {
            if (strtolower($a[0]) === 'attribute') {
                // zend_attribute_attribute_get_flags: the first argument, by any name.
                $args = __reflect('attr_args', $a[3]);
                $flags = Attribute::TARGET_ALL;
                if ($args) {
                    $flags = $args[array_key_first($args)];
                    if (!is_int($flags)) {
                        throw new Error('Attribute::__construct(): Argument #1 ($flags) must be of type int, ' . get_debug_type($flags) . ' given');
                    }
                    if ($flags & ~255) { throw new Error('Invalid attribute flags specified'); }
                }
                break;
            }
        }
        if ($flags === null) { throw new Error('Attempting to use non-attribute class "' . $cls . '" as attribute'); }
        $target = $this->__d[1];
        if (!($target & $flags)) {
            throw new Error('Attribute "' . $cls . '" cannot target ' . self::__targets($target) . ' (allowed targets: ' . self::__targets($flags) . ')');
        }
        if (isset($this->__d[4])) { throw new Error($this->__d[4]); }
        if (!$c['internal'] && !($flags & 128) && $this->__d[2]) {
            throw new Error('Attribute "' . $cls . '" must not be repeated');
        }
        if ($this->__d[3][0] === 'internal') { return new $cls(...$this->__d[3][1]); }
        return __reflect('attr_new', $this->__d[3], $cls);
    }
    public static function __targets($f) {
        $n = ['class', 'function', 'method', 'property', 'class constant', 'parameter', 'constant'];
        $o = [];
        foreach ($n as $i => $s) { if ($f & (1 << $i)) { $o[] = $s; } }
        return implode(', ', $o);
    }
    public function __toString(): string {
        $s = 'Attribute [ ' . $this->__d[0] . ' ]';
        if ($this->__d[3][0] === 'internal') {
            $a = [];
            foreach ($this->__d[3][1] as $n => $v) { $a[] = [$n, false, $v]; }
        } else {
            $a = __reflect('attr_show', $this->__d[3]);
        }
        if (!$a) { return $s . "\n"; }
        $s .= " {\n  - Arguments [" . count($a) . "] {\n";
        foreach ($a as $i => [$n, $ast, $v]) {
            $s .= '    Argument #' . $i . ' [ ' . ($n === null ? '' : $n . ' = ') . ($ast ? $v : Reflection::__fmt($v)) . " ]\n";
        }
        return $s . "  }\n}\n";
    }
}

abstract class ReflectionFunctionAbstract implements Reflector {
    private function __clone(): void { throw new ReflectionException('Cannot clone object using __clone()'); }
    public string $name;
    protected $__i;
    protected $__l;
    public function inNamespace(): bool { return $this->__i['ns'] !== ''; }
    public function isClosure(): bool { return $this->__l instanceof Closure && ($this->__i['class'] ?? null) !== 'Closure'; }
    public function isDeprecated(): bool { return ($this->__i['deprecated'] ?? false) || Reflection::__deprecated($this->__i['attrs']); }
    public function isInternal(): bool { return $this->__i['internal']; }
    public function isUserDefined(): bool { return !$this->__i['internal']; }
    public function isGenerator(): bool { return $this->__i['generator']; }
    public function isVariadic(): bool { return $this->__i['variadic']; }
    public function isStatic(): bool { return $this->__i['static']; }
    public function getClosureThis(): ?object { return $this->__i['this'] ?? null; }
    public function getClosureScopeClass(): ?ReflectionClass { $s = $this->__i['scope'] ?? null; return $s === null ? null : Reflection::__class($s); }
    public function getClosureCalledClass(): ?ReflectionClass { $s = $this->__i['calledScope'] ?? null; return $s === null ? null : Reflection::__class($s); }
    public function getClosureUsedVariables(): array { return $this->__i['used'] ?? []; }
    public function getDocComment(): string|false { return $this->__i['doc']; }
    public function getStartLine(): int|false { return $this->__i['start']; }
    public function getEndLine(): int|false { return $this->__i['end']; }
    public function getExtension(): ?ReflectionExtension { return $this->__i['ext'] === false ? null : new ReflectionExtension($this->__i['ext']); }
    public function getExtensionName(): string|false { return $this->__i['ext']; }
    public function getFileName(): string|false { return $this->__i['file']; }
    public function getName(): string { return $this->__i['name']; }
    public function getNamespaceName(): string { return $this->__i['ns']; }
    public function getNumberOfParameters(): int { return count($this->__i['params']); }
    public function getNumberOfRequiredParameters(): int { return $this->__i['nreq']; }
    public function getParameters(): array {
        return __reflect('param_objects', $this->__l, $this->__i);
    }
    public function getShortName(): string { return $this->__i['short']; }
    public function getStaticVariables(): array { return $this->__i['internal'] ? [] : __reflect('statics', $this->__l); }
    public function returnsReference(): bool { return $this->__i['returnsRef']; }
    public function hasReturnType(): bool { return $this->__i['ret'] !== null; }
    public function getReturnType(): ?ReflectionType { return Reflection::__type($this->__i['ret']); }
    public function hasTentativeReturnType(): bool { return ($this->__i['tentative'] ?? null) !== null; }
    public function getTentativeReturnType(): ?ReflectionType { return Reflection::__type($this->__i['tentative'] ?? null); }
    public function getAttributes(?string $name = null, int $flags = 0): array {
        $d = $this->__i['attrs'];
        if (!$d && $this->__i['internal'] && !isset($this->__i['class'])) { $d = Reflection::__internal(__reflect_ext('deprecated_function', $this->name), 2); }
        return Reflection::__attrs($d, $name, $flags, 'ReflectionFunctionAbstract');
    }
    /** php_reflection.c _function_string; $scope: the class it was looked up in. */
    public function __str($scope = null, $indent = '') {
        $i = $this->__i;
        $m = $this instanceof ReflectionMethod;
        $closure = $this->isClosure();
        $fscope = $m ? $i['class'] : ($closure ? ($i['scope'] ?? null) : null);
        $s = $i['doc'] !== false ? $indent . $i['doc'] . "\n" : '';
        $s .= $indent . ($closure ? 'Closure [ ' : ($fscope !== null ? 'Method [ ' : 'Function [ '));
        $s .= $i['internal'] ? '<internal' : '<user';
        if ($this->isDeprecated()) { $s .= ', deprecated'; }
        if ($i['internal'] && $i['ext'] !== false) { $s .= ':' . $i['ext']; }
        if ($scope !== null && $fscope !== null) {
            if (strcasecmp($fscope, $scope) !== 0) {
                $s .= ', inherits ' . $fscope;
            } elseif (($par = get_parent_class($fscope)) !== false && method_exists($par, $i['name'])) {
                $pm = new ReflectionMethod($par, $i['name']);
                if (strcasecmp($pm->class, $fscope) !== 0 && !$pm->isPrivate()) { $s .= ', overwrites ' . $pm->class; }
            }
        }
        if ($fscope !== null && ($p = array_key_exists('prototype', $i) ? $i['prototype'] : __reflect('method_prototype', $scope ?? $fscope, $i['name'])) !== null) { $s .= ', prototype ' . $p; }
        if ($m && strcasecmp($i['name'], '__construct') === 0) { $s .= ', ctor'; }
        $s .= '> ';
        if ($i['abstract'] ?? false) { $s .= 'abstract '; }
        if ($i['final'] ?? false) { $s .= 'final '; }
        if ($i['static']) { $s .= 'static '; }
        if ($fscope !== null) {
            $v = $i['vis'] ?? 1;
            $s .= ($v === 4 ? 'private' : ($v === 2 ? 'protected' : 'public')) . ' method ';
        } else {
            $s .= 'function ';
        }
        if ($i['returnsRef']) { $s .= '&'; }
        $s .= $i['name'] . " ] {\n";
        if (!$i['internal']) { $s .= $indent . '  @@ ' . $i['file'] . ' ' . $i['start'] . ' - ' . $i['end'] . "\n"; }
        $pi = $indent . '  ';
        // The closure's static variables, bound and `static` ones.
        $used = $closure && !$i['internal'] ? __reflect('statics', $this->__l) : [];
        if ($closure && !$i['internal'] && $used !== []) {
            $s .= "\n" . $pi . '- Bound Variables [' . count($used) . "] {\n";
            $n = 0;
            foreach ($used as $k => $_) { $s .= $pi . '    Variable #' . $n++ . ' [ $' . $k . " ]\n"; }
            $s .= $pi . "}\n";
        }
        $ret = $i['ret'] ?? null;
        $tent = $i['tentative'] ?? null;
        $params = $this->getParameters();
        // An internal function always has arginfo; the closure invoke
        // handler has the closure's (none without parameters or a type).
        if (($i['internal'] && !isset($i['userArgInfo'])) || $params !== [] || $ret !== null || $tent !== null) {
            $s .= "\n" . $pi . '- Parameters [' . count($params) . "] {\n";
            foreach ($params as $p) { $s .= $pi . '  ' . $p . "\n"; }
            $s .= $pi . "}\n";
        }
        if ($ret !== null || $tent !== null) {
            $s .= '  ' . $indent . '- ' . ($ret === null ? 'Tentative return' : 'Return') . ' [ ' . Reflection::__tstr($ret ?? $tent) . " ]\n";
        }
        unset($p);
        Reflection::__free($params);
        return $s . $indent . "}\n";
    }
}

class ReflectionFunction extends ReflectionFunctionAbstract {
    const IS_DEPRECATED = 2048;
    public function __construct(Closure|string $function) {
        $i = is_string($function) && str_contains($function, '::') ? null : __reflect('fn', $function);
        if ($i === null) { throw new ReflectionException('Function ' . $function . '() does not exist'); }
        $this->__i = $i;
        $this->__l = $function instanceof Closure ? $function : $i['loc'];
        $this->name = $i['name'];
    }
    public function __toString(): string { return $this->__str(); }
    public function isAnonymous(): bool { return isset($this->__i['closure']) && str_starts_with($this->__i['name'], '{closure'); }
    #[\Deprecated(since: '8.0', message: "as ReflectionFunction can no longer be constructed for disabled functions")]
    public function isDisabled(): bool { return false; }
    public function invoke(mixed ...$args): mixed { return call_user_func_array($this->__l, $args); }
    public function invokeArgs(array $args = []): mixed { return call_user_func_array($this->__l, $args); }
    public function getClosure(): Closure { return __reflect('closure', $this->__l, null); }
}

class ReflectionMethod extends ReflectionFunctionAbstract {
    const IS_STATIC = 16;
    const IS_PUBLIC = 1;
    const IS_PROTECTED = 2;
    const IS_PRIVATE = 4;
    const IS_ABSTRACT = 64;
    const IS_FINAL = 32;
    public string $class;
    // The reflected class (intern->ce): $class or one that inherits from it.
    private $__r;
    public function __construct(object|string $objectOrMethod, ?string $method = null) {
        if (self::$__hookOf !== null) {
            $of = self::$__hookOf;
            self::$__hookOf = null;
            $i = __reflect('fn', $of);
            if ($of instanceof Closure) {
                $i += ['class' => $i['scope'], 'vis' => 1, 'modifiers' => $i['static'] ? 17 : 1, 'abstract' => false, 'final' => false, 'prototype' => null];
                [$this->__i, $this->__l, $this->name, $this->class] = [$i, $of, $i['name'], $i['class']];
                return;
            }
            $this->__i = $i;
            $this->__l = [$i['class'], $i['name']];
            $this->name = $i['name'];
            $this->class = $i['class'];
            return;
        }
        if ($method === null && !is_string($objectOrMethod)) {
            throw new ValueError('ReflectionMethod::__construct(): Argument #2 ($method) cannot be null when argument #1 ($objectOrMethod) is an object');
        }
        $this->__init($objectOrMethod, $method, '__construct(): Argument #1 ($objectOrMethod)');
    }
    // instantiate_reflection_method, once the arguments are parsed.
    private function __init($objectOrMethod, $method, $arg) {
        if ($method === null) {
            if (!str_contains($objectOrMethod, '::')) {
                throw new ReflectionException('ReflectionMethod::' . $arg . ' must be a valid method name');
            }
            $p = explode('::', $objectOrMethod, 2);
            $objectOrMethod = $p[0];
            $method = $p[1];
        }
        if ($objectOrMethod instanceof Closure && strcasecmp($method, '__invoke') === 0) {
            // php's closure invoke handler: an internal public method of
            // Closure with the closure's own signature.
            $i = __reflect('fn', $objectOrMethod);
            // A method's closure has its prototype.
            $of = str_starts_with($i['name'], '{closure') ? null : ($i['scope'] ?? null);
            $proto = $i['prototype'] ?? null;
            $proto ??= $of === null ? null : __reflect('method_prototype', $of, $i['name']);
            $protoName = $i['name'];
            unset($i['closure'], $i['this'], $i['scope'], $i['calledScope'], $i['used']);
            // A user closure's arginfo is ZEND_ACC_USER_ARG_INFO here: no
            // default values (an internal function's FCC keeps its own).
            $user = !$i['internal'] || isset($i['userArgInfo']);
            if ($user) {
                foreach ($i['params'] as $k => $p) {
                    $i['params'][$k] = ['hasDefault' => false, 'defaultConst' => null, 'defaultText' => null] + $p;
                }
            }
            // zend_get_closure_invoke_method keeps the function's attributes.
            $i = ['name' => '__invoke', 'short' => '__invoke', 'ns' => '', 'class' => 'Closure', 'internal' => true,
                  'ext' => false, 'userArgInfo' => $user ?: null, 'file' => false, 'start' => false, 'end' => false, 'doc' => false,
                  'vis' => 1, 'modifiers' => 1, 'static' => false, 'abstract' => false, 'final' => false,
                  'prototype' => $proto, 'prototypeName' => $protoName] + $i;
            $this->__i = $i;
            $this->__l = $objectOrMethod;
            $this->name = '__invoke';
            $this->class = 'Closure';
            return;
        }
        if (is_object($objectOrMethod)) {
            $cn = __reflect('class_of', $objectOrMethod);
        } else {
            $c = __reflect('class', $objectOrMethod, true);
            if ($c === null) { throw new ReflectionException('Class "' . $objectOrMethod . '" does not exist'); }
            $cn = $c['name'];
        }
        $i = str_starts_with($method, '$') ? null : __reflect('fn', [$cn, $method]);
        if ($i === null) {
            throw new ReflectionException('Method ' . $cn . '::' . $method . '() does not exist');
        }
        $this->__i = $i;
        $this->__l = [$i['class'], $i['name']];
        $this->__r = $cn;
        $this->name = $i['name'];
        $this->class = $i['class'];
    }
    // common.prototype's class.
    private function __proto() {
        $i = $this->__i;
        return array_key_exists('prototype', $i) ? $i['prototype'] : __reflect('method_prototype', $this->__r ?? $this->class, $this->name);
    }
    // The __invoke() getMethod() and getMethods() give (its intern->obj is not set): invoke() takes any closure.
    public function __anyClosure(): void { $this->__i['anyClosure'] = true; }
    private static $__hookOf = null;
    /** A property hook's ReflectionMethod (ReflectionProperty::getHook). */
    public static function __hook($class, $prop, $kind) {
        self::$__hookOf = [$class, $prop, $kind];
        try { return new ReflectionMethod($class, $prop); } finally { self::$__hookOf = null; }
    }
    /** The function of a closure that has a scope (reflection_method_factory). */
    public static function __ofClosure($closure) {
        self::$__hookOf = $closure;
        try { return new ReflectionMethod('', ''); } finally { self::$__hookOf = null; }
    }
    public static function createFromMethodName(string $method): static {
        $o = __reflect_new_instance_noctor(static::class);
        $o->__init($method, null, 'createFromMethodName(): Argument #1 ($method)');
        return $o;
    }
    public function __toString(): string { return $this->__str($this->__r ?? $this->class); }
    public function isPublic(): bool { return $this->__i['vis'] === 1; }
    public function isPrivate(): bool { return $this->__i['vis'] === 4; }
    public function isProtected(): bool { return $this->__i['vis'] === 2; }
    public function isAbstract(): bool { return $this->__i['abstract']; }
    public function isFinal(): bool { return $this->__i['final']; }
    public function isConstructor(): bool { return strtolower($this->name) === '__construct'; }
    public function isDestructor(): bool { return strtolower($this->name) === '__destruct'; }
    public function getClosure(?object $object = null): Closure {
        if ($this->__i['abstract']) { throw new ReflectionException('Trying to create a closure from abstract method ' . $this->class . '::' . $this->name . '()'); }
        if (!$this->__i['static'] && $object === null) {
            throw new ValueError('ReflectionMethod::getClosure(): Argument #1 ($object) cannot be null for non-static methods');
        }
        if (!$this->__i['static'] && !($object instanceof $this->class)) {
            throw new ReflectionException('Given object is not an instance of the class this method was declared in');
        }
        return __reflect('closure', $this->__l, $object);
    }
    public function getModifiers(): int { return $this->__i['modifiers']; }
    // invoke() repeats invokeArgs() instead of calling it: a nested prelude
    // call would add a frame to the backtrace of what the method throws.
    // reflection_method_invoke refuses an abstract method before it parses
    // the arguments.
    public function invoke($object = null, mixed ...$args): mixed {
        if ($this->__i['abstract']) { throw new ReflectionException('Trying to invoke abstract method ' . $this->class . '::' . $this->name . '()'); }
        if (func_num_args() < 1) { throw new ArgumentCountError('ReflectionMethod::invoke() expects at least 1 argument, 0 given'); }
        $object = __zpp_arg('ReflectionMethod::invoke', 1, 'object', '?object', $object);
        if ($this->__i['static']) {
            if ($object !== null) { __reflect('deprecated', 'Calling ReflectionMethod::invoke() for static method ' . $this->class . '::' . $this->name . '() does not need an object parameter'); }
            if ($this->__l instanceof Closure) { return call_user_func_array($this->__l, $args); }
            return __reflect_invoke($this->__r, $this->class, $this->name, $args);
        }
        if ($object === null) { throw new ReflectionException('Trying to invoke non static method ' . $this->class . '::' . $this->name . '() without an object'); }
        if ($this->__l instanceof Closure) {
            // (a closure's function with a scope: __ofClosure)
            if ($this->class !== 'Closure' && $object instanceof $this->class) { return call_user_func_array($this->__l->bindTo($object), $args); }
            if (!($object instanceof Closure)) { throw new ReflectionException('Given object is not an instance of the class this method was declared in'); }
            if (!isset($this->__i['anyClosure']) && !__reflect('same_closure', $this->__l, $object)) { throw new ReflectionException('Given Closure is not the same as the reflected Closure'); }
            return call_user_func_array([$object, '__invoke'], $args);
        }
        return __reflect_invoke($object, $this->class, $this->name, $args);
    }
    public function invokeArgs($object = null, $args = []): mixed {
        if ($this->__i['abstract']) { throw new ReflectionException('Trying to invoke abstract method ' . $this->class . '::' . $this->name . '()'); }
        if (func_num_args() !== 2) { throw new ArgumentCountError('ReflectionMethod::invokeArgs() expects exactly 2 arguments, ' . func_num_args() . ' given'); }
        $object = __zpp_arg('ReflectionMethod::invokeArgs', 1, 'object', '?object', $object);
        $args = __zpp_arg('ReflectionMethod::invokeArgs', 2, 'args', 'array', $args);
        if ($this->__i['static']) {
            if ($object !== null) { __reflect('deprecated', 'Calling ReflectionMethod::invokeArgs() for static method ' . $this->class . '::' . $this->name . '() does not need an object parameter'); }
            if ($this->__l instanceof Closure) { return call_user_func_array($this->__l, $args); }
            return __reflect_invoke($this->__r, $this->class, $this->name, $args);
        }
        if ($object === null) { throw new ReflectionException('Trying to invoke non static method ' . $this->class . '::' . $this->name . '() without an object'); }
        if ($this->__l instanceof Closure) {
            // (a closure's function with a scope: __ofClosure)
            if ($this->class !== 'Closure' && $object instanceof $this->class) { return call_user_func_array($this->__l->bindTo($object), $args); }
            if (!($object instanceof Closure)) { throw new ReflectionException('Given object is not an instance of the class this method was declared in'); }
            if (!isset($this->__i['anyClosure']) && !__reflect('same_closure', $this->__l, $object)) { throw new ReflectionException('Given Closure is not the same as the reflected Closure'); }
            return call_user_func_array([$object, '__invoke'], $args);
        }
        return __reflect_invoke($object, $this->class, $this->name, $args);
    }
    public function getDeclaringClass(): ReflectionClass { return Reflection::__class($this->class); }
    public function getPrototype(): ReflectionMethod {
        $p = $this->__proto();
        if ($p === null) { throw new ReflectionException('Method ' . ($this->__r ?? $this->class) . '::' . $this->name . '() does not have a prototype'); }
        return Reflection::__fn([$p, $this->__i['prototypeName'] ?? $this->name]);
    }
    public function hasPrototype(): bool { return $this->__proto() !== null; }
    #[\Deprecated(since: '8.5', message: "as it has no effect since PHP 8.1")]
    public function setAccessible(bool $accessible): void {}
}

class ReflectionParameter implements Reflector {
    private function __clone(): void { throw new ReflectionException('Cannot clone object using __clone()'); }
    public string $name;
    private $__l; private $__f; private $__p;
    public function __construct($function, int|string $param) {
        if (is_string($function)) {
            if (str_contains($function, '::') || __reflect('fn', $function) === null) { throw new ReflectionException('Function ' . $function . '() does not exist'); }
            $f = new ReflectionFunction($function);
        } elseif (is_array($function)) {
            if (!array_key_exists(0, $function) || !array_key_exists(1, $function)) {
                throw new ReflectionException('Expected array($object, $method) or array($classname, $method)');
            }
            $c = $function[0];
            if (is_object($c)) {
                $cn = __reflect('class_of', $c);
            } else {
                $c = (string)$c;
                $cr = __reflect('class', $c, true);
                if ($cr === null) { throw new ReflectionException('Class "' . $c . '" does not exist'); }
                $cn = $cr['name'];
            }
            $m = (string)$function[1];
            if ($c instanceof Closure && strcasecmp($m, '__invoke') === 0) {
                $f = new ReflectionMethod($c, '__invoke');
            } else {
                if (str_starts_with($m, '$') || __reflect('fn', [$cn, $m]) === null) { throw new ReflectionException('Method ' . $cn . '::' . $m . '() does not exist'); }
                $f = new ReflectionMethod($cn, $m);
            }
        } elseif ($function instanceof Closure) {
            $f = new ReflectionFunction($function);
        } elseif (is_object($function)) {
            $cn = __reflect('class_of', $function);
            if (__reflect('fn', [$cn, '__invoke']) === null) { throw new ReflectionException('Method ' . $cn . '::__invoke() does not exist'); }
            $f = new ReflectionMethod($cn, '__invoke');
        } else {
            $t = match (true) { $function === null => 'null', is_bool($function) => var_export($function, true), default => get_debug_type($function) };
            throw new ReflectionException('ReflectionParameter::__construct(): Argument #1 ($function) must be a string, an array(class, method), or a callable object, ' . $t . ' given');
        }
        if (is_int($param) && $param < 0) { throw new ValueError('ReflectionParameter::__construct(): Argument #2 ($param) must be greater than or equal to 0'); }
        $found = null;
        $list = $f->getParameters();
        foreach ($list as $rp) {
            if (is_int($param) ? $rp->getPosition() === $param : $rp->name === $param) { $found = $rp; break; }
        }
        if ($found === null) { throw new ReflectionException('The parameter specified by its ' . (is_int($param) ? 'offset' : 'name') . ' could not be found'); }
        [$this->__l, $this->__f, $this->__p] = [$found->__l, $found->__f, $found->__p];
        $this->name = $this->__p['name'];
        // (the objects made here are freed last first)
        unset($found, $rp);
        Reflection::__free($list);
    }
    public function getName(): string { return $this->__p['name']; }
    public function isPassedByReference(): bool { return $this->__p['byref']; }
    public function canBePassedByValue(): bool { return !$this->__p['byref'] || ($this->__p['preferRef'] ?? false); }
    public function getDeclaringFunction(): ReflectionFunctionAbstract {
        // The closure invoke handler's parameters belong to Closure::__invoke.
        if ($this->__l instanceof Closure && ($this->__f['class'] ?? null) === 'Closure') { return new ReflectionMethod($this->__l, '__invoke'); }
        if ($this->__l instanceof Closure && isset($this->__f['scope'])) { return ReflectionMethod::__ofClosure($this->__l); }
        return Reflection::__fn($this->__l);
    }
    public function getDeclaringClass(): ?ReflectionClass {
        if (isset($this->__f['class'])) { return Reflection::__class($this->__f['class']); }
        $s = $this->__f['scope'] ?? null;
        return $s === null ? null : Reflection::__class($s);
    }
    #[\Deprecated(since: '8.0', message: "use ReflectionParameter::getType() instead")]
    public function getClass(): ?ReflectionClass {
        $t = $this->__p['type'];
        // ZEND_TYPE_HAS_NAME: one class name, maybe beside builtin types.
        if ($t !== null && $t['kind'] === 'union') {
            $names = [];
            foreach ($t['types'] as $u) {
                if ($u['kind'] !== 'named') { return null; }
                if (!$u['builtin']) { $names[] = $u; }
            }
            $t = count($names) === 1 ? $names[0] : null;
        }
        if ($t === null || $t['kind'] !== 'named' || $t['builtin']) { return null; }
        $n = $t['name'];
        if ($n === 'static') { return $this->getDeclaringClass(); }
        if ($n === 'self' || $n === 'parent') {
            $c = $this->getDeclaringClass();
            if ($c === null) { throw new ReflectionException('Parameter uses "' . $n . '" as type but function is not a class member'); }
            if ($n === 'self') { return $c; }
            return $c->getParentClass() ?: throw new ReflectionException('Parameter uses "parent" as type although class does not have a parent');
        }
        return Reflection::__class($n);
    }
    public function hasType(): bool { return $this->__p['type'] !== null; }
    public function getType(): ?ReflectionType { return Reflection::__type($this->__p['type']); }
    #[\Deprecated(since: '8.0', message: "use ReflectionParameter::getType() instead")]
    public function isArray(): bool { $t = $this->__p['type']; return $t !== null && $t['kind'] === 'named' && $t['name'] === 'array'; }
    #[\Deprecated(since: '8.0', message: "use ReflectionParameter::getType() instead")]
    public function isCallable(): bool { $t = $this->__p['type']; return $t !== null && $t['kind'] === 'named' && $t['name'] === 'callable'; }
    public function allowsNull(): bool { return $this->__p['type'] === null || $this->__p['type']['nullable']; }
    public function getPosition(): int { return $this->__p['pos']; }
    public function getDocComment(): string|false { return $this->__p['doc'] ?? false; }
    public function isOptional(): bool { return $this->__p['optional']; }
    public function isDefaultValueAvailable(): bool { return $this->__p['hasDefault']; }
    public function getDefaultValue(): mixed {
        if (!$this->__p['hasDefault']) { throw new ReflectionException('Internal error: Failed to retrieve the default value'); }
        return __reflect('param_default', $this->__l, $this->__p['pos']);
    }
    public function isDefaultValueConstant(): bool {
        if (!$this->__p['hasDefault']) { throw new ReflectionException('Internal error: Failed to retrieve the default value'); }
        return $this->__p['defaultConst'] !== null;
    }
    public function getDefaultValueConstantName(): ?string {
        if (!$this->__p['hasDefault']) { throw new ReflectionException('Internal error: Failed to retrieve the default value'); }
        return $this->__p['defaultConst'];
    }
    public function isVariadic(): bool { return $this->__p['variadic']; }
    public function isPromoted(): bool { return $this->__p['promoted']; }
    public function getAttributes(?string $name = null, int $flags = 0): array { return Reflection::__attrs($this->__p['attrs'], $name, $flags, 'ReflectionParameter'); }
    public function __toString(): string {
        $s = 'Parameter #' . $this->__p['pos'] . ' [ <' . ($this->__p['optional'] ? 'optional' : 'required') . '> ';
        if ($this->__p['type'] !== null) { $s .= Reflection::__tstr($this->__p['type']) . ' '; }
        if ($this->__p['byref']) { $s .= '&'; }
        if ($this->__p['variadic']) { $s .= '...'; }
        $s .= '$' . $this->__p['name'];
        if (array_key_exists('defaultText', $this->__p)) {
            // An internal parameter prints its arginfo default.
            if ($this->__p['optional'] && !$this->__p['variadic']) {
                $s .= ' = ' . ($this->__p['defaultText'] ?? '<default>');
            }
        } elseif ($this->__p['optional'] && !$this->__p['variadic'] && $this->__p['hasDefault']) {
            // format_default_value: a constant AST prints as exported.
            $s .= ' = ' . ($this->__p['defaultAst'] ?? Reflection::__fmt($this->getDefaultValue()));
        }
        return $s . ' ]';
    }
}

class ReflectionClass implements Reflector {
    private function __clone(): void { throw new ReflectionException('Cannot clone object using __clone()'); }
    const IS_IMPLICIT_ABSTRACT = 16;
    const IS_EXPLICIT_ABSTRACT = 64;
    const IS_FINAL = 32;
    const IS_READONLY = 65536;
    const SKIP_INITIALIZATION_ON_SERIALIZE = 8;
    const SKIP_DESTRUCTOR = 16;
    public string $name;
    protected $__c;
    protected $__o;
    public function __construct(object|string $objectOrClass) {
        if (is_object($objectOrClass)) {
            // Only a ReflectionObject keeps the object (php's intern->obj):
            // dynamic properties and the closure's __invoke come from it.
            if ($this instanceof ReflectionObject) { $this->__o = $objectOrClass; }
            $objectOrClass = __reflect('class_of', $objectOrClass);
        }
        $c = __reflect('class', $objectOrClass, true);
        if ($c === null) { throw new ReflectionException('Class "' . $objectOrClass . '" does not exist', -1); }
        $this->__c = $c;
        $this->name = $c['name'];
    }
    public function __toString(): string { return $this->__str(''); }
    /** php_reflection.c _class_string. */
    public function __str($indent) {
        $c = $this->__c;
        $sub = $indent . '    ';
        $s = $c['doc'] !== false ? $indent . $c['doc'] . "\n" : '';
        $kind = $c['kind'];
        if ($this instanceof ReflectionObject) {
            $s .= $indent . 'Object of class [ ';
        } else {
            $s .= $indent . match ($kind) { 'interface' => 'Interface', 'trait' => 'Trait', 'enum' => 'Enum', default => 'Class' } . ' [ ';
        }
        $s .= $c['internal'] ? '<internal' . ($this->getExtensionName() !== false ? ':' . $this->getExtensionName() : '') : '<user';
        $s .= '> ';
        // ce->get_iterator: a Traversable class, or one iterating its
        // hooked properties (zend_hooked_object_get_iterator).
        $iter = ($kind !== 'interface' && $kind !== 'trait' && $this->implementsInterface('Traversable')) || $c['hooked_iter'];
        if ($iter) { $s .= '<iterateable> '; }
        if ($kind === 'interface' || $kind === 'trait' || $kind === 'enum') {
            $s .= $kind . ' ';
        } else {
            if ($c['abstract']) { $s .= 'abstract '; }
            if ($c['final']) { $s .= 'final '; }
            if ($c['readonly']) { $s .= 'readonly '; }
            $s .= 'class ';
        }
        $s .= $this->name;
        if ($c['parent'] !== false) { $s .= ' extends ' . $c['parent']; }
        if ($kind === 'enum' && ($bt = (new ReflectionEnum($this->name))->getBackingType()) !== null) { $s .= ': ' . $bt; }
        if ($c['interfaces'] !== []) {
            $s .= ($kind === 'interface' ? ' extends ' : ' implements ') . implode(', ', $c['interfaces']);
        }
        $s .= " ] {\n";
        if (!$c['internal']) { $s .= $indent . '  @@ ' . $c['file'] . ' ' . $c['start'] . '-' . $c['end'] . "\n"; }
        $consts = '';
        $cases = '';
        $nc = 0;
        $ncase = 0;
        $list = $this->getReflectionConstants();
        foreach ($list as $rc) {
            if ($rc->isEnumCase()) { $cases .= $rc->__case($sub); $ncase++; } else { $consts .= $rc->__str($sub); $nc++; }
        }
        unset($rc);
        Reflection::__free($list);
        if ($ncase) { $s .= "\n" . $indent . '  - Enum cases [' . $ncase . "] {\n" . $cases . $indent . "  }\n"; }
        $s .= "\n" . $indent . '  - Constants [' . $nc . "] {\n" . $consts . $indent . "  }\n";
        $sp = '';
        $ip = '';
        $nsp = 0;
        $nip = 0;
        $list = $this->getProperties();
        foreach ($list as $rp) {
            if ($rp->__dynamic()) { continue; }
            if ($rp->isStatic()) { $sp .= $rp->__str($sub); $nsp++; } else { $ip .= $rp->__str($sub); $nip++; }
        }
        unset($rp);
        Reflection::__free($list);
        $s .= "\n" . $indent . '  - Static properties [' . $nsp . "] {\n" . $sp . $indent . "  }\n";
        $sm = '';
        $im = '';
        $nsm = 0;
        $nim = 0;
        $list = $this->getMethods();
        foreach ($list as $rm) {
            if ($rm->isPrivate() && strcasecmp($rm->class, $this->name) !== 0) { continue; }
            // _class_string walks the function table: no invoke handler.
            if ($this->name === 'Closure' && $rm->name === '__invoke') { continue; }
            if ($rm->isStatic()) { $sm .= "\n" . $rm->__str($this->name, $sub); $nsm++; } else { $im .= "\n" . $rm->__str($this->name, $sub); $nim++; }
        }
        unset($rm);
        Reflection::__free($list);
        $s .= "\n" . $indent . '  - Static methods [' . $nsm . '] {' . ($nsm ? $sm : "\n") . $indent . "  }\n";
        $s .= "\n" . $indent . '  - Properties [' . $nip . "] {\n" . $ip . $indent . "  }\n";
        if ($this instanceof ReflectionObject) {
            $dp = '';
            $nd = 0;
            foreach (__reflect('obj_props', $this->__o) as $n) {
                // (properties_info has a private of a parent too)
                if (is_string($n) && $n !== '' && $n[0] !== "\0" && !__reflect('prop_known', $this->name, $n)) { $dp .= $sub . 'Property [ <dynamic> public $' . $n . " ]\n"; $nd++; }
            }
            $s .= "\n" . $indent . '  - Dynamic properties [' . $nd . "] {\n" . $dp . $indent . "  }\n";
        }
        $s .= "\n" . $indent . '  - Methods [' . $nim . '] {' . ($nim ? $im : "\n") . $indent . "  }\n";
        return $s . $indent . "}\n";
    }
    public function getName(): string { return $this->__c['name']; }
    public function isInternal(): bool { return $this->__c['internal']; }
    public function isUserDefined(): bool { return !$this->__c['internal']; }
    public function isAnonymous(): bool { return $this->__c['anon']; }
    public function isInstantiable(): bool { return $this->__c['instantiable']; }
    public function isCloneable(): bool { return $this->__c['cloneable']; }
    public function getFileName(): string|false { return $this->__c['file']; }
    public function getStartLine(): int|false { return $this->__c['start']; }
    public function getEndLine(): int|false { return $this->__c['end']; }
    public function getDocComment(): string|false { return $this->__c['doc']; }
    public function getConstructor(): ?ReflectionMethod { return __reflect('method_object', $this->name, '__construct'); }
    public function hasMethod(string $name): bool {
        if ($this->name === 'Closure' && strcasecmp($name, '__invoke') === 0) { return true; }
        return __reflect('has_method', $this->name, $name);
    }
    private function __closureInvoke(): ReflectionMethod {
        $m = new ReflectionMethod($this->__o ?? static function () {}, '__invoke');
        $m->__anyClosure();
        return $m;
    }
    public function getMethod(string $name): ReflectionMethod {
        if ($this->name === 'Closure' && strcasecmp($name, '__invoke') === 0) { return $this->__closureInvoke(); }
        return __reflect('method_object', $this->name, $name)
            ?? throw new ReflectionException('Method ' . $this->name . '::' . $name . '() does not exist');
    }
    public function getMethods(?int $filter = null): array {
        $o = __reflect('method_objects', $this->name, $filter);
        // The closure invoke handler (an empty one without an object).
        if ($this->name === 'Closure' && ($filter === null || ($filter & ReflectionMethod::IS_PUBLIC))) {
            $o[] = $this->__closureInvoke();
        }
        return $o;
    }
    public function hasProperty(string $name): bool {
        if (__reflect('has_prop', $this->name, $name)) { return true; }
        if ($this->__o !== null) { return in_array($name, __reflect('obj_props', $this->__o), true); }
        return false;
    }
    public function getProperty(string $name): ReflectionProperty {
        if ($this->hasProperty($name)) { return new ReflectionProperty($this->__o ?? $this->name, $name); }
        $cls = $this->name;
        if (($at = strpos($name, '::')) !== false) {
            // A fully qualified `Class::prop`.
            $cn = substr($name, 0, $at);
            $n = substr($name, $at + 2);
            $c = __reflect('class', $cn, true);
            if ($c === null) { throw new ReflectionException('Class "' . $cn . '" does not exist', -1); }
            if (!is_a($cls, $c['name'], true)) {
                throw new ReflectionException('Fully qualified property name ' . $c['name'] . '::$' . $n . ' does not specify a base class of ' . $cls, -1);
            }
            $cls = $c['name'];
            foreach (__reflect('props', $cls) as $p) {
                if ($p[0] === $n) { return new ReflectionProperty($cls, $n); }
            }
        }
        throw new ReflectionException('Property ' . $cls . '::$' . ($n ?? $name) . ' does not exist');
    }
    public function getProperties(?int $filter = null): array {
        $o = __reflect('prop_objects', $this->name, $filter);
        if ($this->__o !== null && ($filter === null || ($filter & 1))) {
            foreach (__reflect('obj_props', $this->__o) as $n) { $o[] = ReflectionProperty::__ofTable($this->__o, $n); }
        }
        return $o;
    }
    public function hasConstant(string $name): bool {
        foreach (__reflect('consts', $this->name) as $c) { if ($c[0] === $name) { return true; } }
        return false;
    }
    public function getConstants(?int $filter = null): array {
        $o = [];
        foreach (__reflect('consts', $this->name) as $c) {
            $v = __reflect('const_value', $this->name, $c[0]);
            if ($filter === null || (__reflect('const', $this->name, $c[0])['modifiers'] & $filter)) { $o[$c[0]] = $v; }
        }
        return $o;
    }
    public function getReflectionConstants(?int $filter = null): array {
        $o = [];
        foreach (__reflect('consts', $this->name) as $c) {
            $rc = new ReflectionClassConstant($this->name, $c[0]);
            if ($filter === null || ($rc->getModifiers() & $filter)) { $o[] = $rc; }
        }
        return $o;
    }
    public function getConstant(string $name): mixed {
        $o = $this->getConstants();
        if (!array_key_exists($name, $o)) {
            __reflect('deprecated', 'ReflectionClass::getConstant() for a non-existent constant is deprecated, use ReflectionClass::hasConstant() to check if the constant exists');
            return false;
        }
        return $o[$name];
    }
    public function getReflectionConstant(string $name): ReflectionClassConstant|false {
        return $this->hasConstant($name) ? new ReflectionClassConstant($this->name, $name) : false;
    }
    public function getInterfaces(): array { $o = []; foreach ($this->__c['interfaces'] as $i) { $o[$i] = Reflection::__class($i); } return $o; }
    public function getInterfaceNames(): array { return $this->__c['interfaces']; }
    public function isInterface(): bool { return $this->__c['kind'] === 'interface'; }
    public function getTraits(): array { $o = []; foreach ($this->__c['traits'] as $t) { $o[$t] = Reflection::__class($t); } return $o; }
    public function getTraitNames(): array { return $this->__c['traits']; }
    public function getTraitAliases(): array { return $this->__c['trait_aliases']; }
    public function isTrait(): bool { return $this->__c['kind'] === 'trait'; }
    public function isEnum(): bool { return $this->__c['kind'] === 'enum'; }
    public function isAbstract(): bool { return $this->__c['abstract']; }
    public function isFinal(): bool { return $this->__c['final']; }
    public function isReadOnly(): bool { return $this->__c['readonly']; }
    public function getModifiers(): int { return $this->__c['modifiers']; }
    public function isInstance(object $object): bool { return $object instanceof $this->name; }
    public function newInstance(mixed ...$args): object {
        // object_init_ex refuses the class before its constructor is looked at.
        if ($this->__c['abstract'] || $this->__c['kind'] !== 'class') { $cls = $this->name; return new $cls(); }
        $ctor = __reflect('fn', [$this->name, '__construct']);
        $prev = null;
        // zend_std_get_constructor, from the class's own scope.
        if ($ctor !== null && $ctor['vis'] === 4 && $ctor['class'] !== $this->name) {
            $prev = new Error('Call to private ' . $ctor['class'] . '::' . $ctor['name'] . '() from scope ' . $this->name);
        } elseif ($ctor === null || $this->name === 'Closure') {
            // An internal class's get_constructor handler may refuse it
            // (PDORow, CurlHandle): `new` runs that hidden stand-in.
            if ($this->__c['internal']) { $cls = $this->name; try { $o = new $cls(); } catch (Error|Exception $prev) {} }
            else { $o = __reflect_new_instance_noctor($this->name); }
        }
        if ($prev !== null || isset($o)) {
            // ZEND_NUM_ARGS(): named arguments are not counted.
            $argc = 0;
            foreach ($args as $k => $_) { if (is_int($k)) { $argc++; } }
            if ($argc > 0) { throw new ReflectionException('Class ' . $this->name . ' does not have a constructor, so you cannot pass any constructor arguments', 0, $prev); }
            if ($prev !== null) { throw $prev; }
            return $o;
        }
        if ($ctor['vis'] !== 1) { throw new ReflectionException('Access to non-public constructor of class ' . $this->name); }
        $cls = $this->name;
        $args = __reflect('ctor_args', $cls, $args);
        return new $cls(...$args);
    }
    public function newInstanceWithoutConstructor(): object {
        if ($this->__c['internal'] && $this->isFinal() && $this->__c['create_object']) {
            throw new ReflectionException('Class ' . $this->name . ' is an internal class marked as final that cannot be instantiated without invoking its constructor');
        }
        return __reflect_new_instance_noctor($this->name);
    }
    public function newInstanceArgs(array $args = []): ?object {
        // object_init_ex refuses the class before its constructor is looked at.
        if ($this->__c['abstract'] || $this->__c['kind'] !== 'class') { $cls = $this->name; return new $cls(); }
        $ctor = __reflect('fn', [$this->name, '__construct']);
        $prev = null;
        // zend_std_get_constructor, from the class's own scope.
        if ($ctor !== null && $ctor['vis'] === 4 && $ctor['class'] !== $this->name) {
            $prev = new Error('Call to private ' . $ctor['class'] . '::' . $ctor['name'] . '() from scope ' . $this->name);
        } elseif ($ctor === null || $this->name === 'Closure') {
            // An internal class's get_constructor handler may refuse it
            // (PDORow, CurlHandle): `new` runs that hidden stand-in.
            if ($this->__c['internal']) { $cls = $this->name; try { $o = new $cls(); } catch (Error|Exception $prev) {} }
            else { $o = __reflect_new_instance_noctor($this->name); }
        }
        if ($prev !== null || isset($o)) {
            $argc = count($args);
            if ($argc > 0) { throw new ReflectionException('Class ' . $this->name . ' does not have a constructor, so you cannot pass any constructor arguments', 0, $prev); }
            if ($prev !== null) { throw $prev; }
            return $o;
        }
        if ($ctor['vis'] !== 1) { throw new ReflectionException('Access to non-public constructor of class ' . $this->name); }
        $cls = $this->name;
        $args = __reflect('ctor_args', $cls, $args);
        return new $cls(...$args);
    }
    public function newLazyGhost(callable $initializer, int $options = 0): object {
        if ($options & ~24) { throw new ReflectionException('ReflectionClass::newLazyGhost(): Argument #2 ($options) contains invalid flags'); }
        if ($options & 16) { throw new ReflectionException('ReflectionClass::newLazyGhost(): Argument #2 ($options) does not accept ReflectionClass::SKIP_DESTRUCTOR'); }
        return __reflect('lazy_make', $this->name, null, $initializer, 2 | $options);
    }
    public function newLazyProxy(callable $factory, int $options = 0): object {
        if ($options & ~24) { throw new ReflectionException('ReflectionClass::newLazyProxy(): Argument #2 ($options) contains invalid flags'); }
        if ($options & 16) { throw new ReflectionException('ReflectionClass::newLazyProxy(): Argument #2 ($options) does not accept ReflectionClass::SKIP_DESTRUCTOR'); }
        return __reflect('lazy_make', $this->name, null, $factory, 1 | $options);
    }
    public function resetAsLazyGhost($object, $initializer, int $options = 0): void {
        if (!($object instanceof $this->name)) { __zpp_arg('ReflectionClass::resetAsLazyGhost', 1, 'object', $this->name, $object); }
        __reflect('lazy_callable', 'ReflectionClass::resetAsLazyGhost(): Argument #2 ($initializer)', $initializer);
        if ($options & ~24) { throw new ReflectionException('ReflectionClass::resetAsLazyGhost(): Argument #3 ($options) contains invalid flags'); }
        if (__reflect('lazy_state', $object) === 1) { throw new ReflectionException('Object is already lazy'); }
        __reflect('lazy_make', $this->name, $object, $initializer, 2 | $options);
    }
    public function resetAsLazyProxy($object, $factory, int $options = 0): void {
        if (!($object instanceof $this->name)) { __zpp_arg('ReflectionClass::resetAsLazyProxy', 1, 'object', $this->name, $object); }
        __reflect('lazy_callable', 'ReflectionClass::resetAsLazyProxy(): Argument #2 ($factory)', $factory);
        if ($options & ~24) { throw new ReflectionException('ReflectionClass::resetAsLazyProxy(): Argument #3 ($options) contains invalid flags'); }
        if (__reflect('lazy_state', $object) === 1) { throw new ReflectionException('Object is already lazy'); }
        __reflect('lazy_make', $this->name, $object, $factory, 1 | $options);
    }
    public function isUninitializedLazyObject($object): bool {
        if (!($object instanceof $this->name)) { __zpp_arg('ReflectionClass::isUninitializedLazyObject', 1, 'object', $this->name, $object); }
        return __reflect('lazy_state', $object) === 1;
    }
    public function initializeLazyObject($object): object {
        if (!($object instanceof $this->name)) { __zpp_arg('ReflectionClass::initializeLazyObject', 1, 'object', $this->name, $object); }
        return __reflect('lazy_init', $object);
    }
    public function markLazyObjectAsInitialized($object): object {
        if (!($object instanceof $this->name)) { __zpp_arg('ReflectionClass::markLazyObjectAsInitialized', 1, 'object', $this->name, $object); }
        return __reflect('lazy_mark', $object);
    }
    public function getLazyInitializer($object): ?callable {
        if (!($object instanceof $this->name)) { __zpp_arg('ReflectionClass::getLazyInitializer', 1, 'object', $this->name, $object); }
        return __reflect('lazy_initializer', $object);
    }
    public function getParentClass(): ReflectionClass|false { return $this->__c['parent'] === false ? false : Reflection::__class($this->__c['parent']); }
    public function isSubclassOf(ReflectionClass|string $class): bool {
        if ($class instanceof ReflectionClass) { $class = $class->name; }
        $c = __reflect('class', $class, true);
        if ($c === null) { throw new ReflectionException('Class "' . $class . '" does not exist'); }
        return strcasecmp($c['name'], $this->name) !== 0 && __reflect('is_a', $this->name, $c['name']);
    }
    public function getStaticProperties(): array { return __reflect('static_props', $this->name); }
    public function getStaticPropertyValue(string $name, mixed $default = null): mixed {
        $all = __reflect('static_props', $this->name);
        if (array_key_exists($name, $all)) { return $all[$name]; }
        if (func_num_args() > 1) { return $default; }
        // (An uninitialized typed static is left out of static_props.)
        if (property_exists($this->name, $name) && (new ReflectionProperty($this->name, $name))->isStatic()) {
            throw new Error('Typed property ' . $this->name . '::$' . $name . ' must not be accessed before initialization');
        }
        throw new ReflectionException('Property ' . $this->name . '::$' . $name . ' does not exist');
    }
    public function setStaticPropertyValue(string $name, mixed $value): void {
        if (!__reflect('set_static', $this->name, $name, $value)) {
            throw new ReflectionException('Property ' . $this->name . '::$' . $name . ' does not exist');
        }
    }
    public function getDefaultProperties(): array { return __reflect('default_props', $this->name, false); }
    public function isIterable(): bool { return $this->__c['iterable']; }
    public function isIterateable(): bool { return $this->__c['iterable']; }
    public function implementsInterface(ReflectionClass|string $interface): bool {
        if ($interface instanceof ReflectionClass) { $interface = $interface->name; }
        $c = __reflect('class', $interface, true);
        if ($c === null) { throw new ReflectionException('Interface "' . $interface . '" does not exist'); }
        if ($c['kind'] !== 'interface') { throw new ReflectionException($c['name'] . ' is not an interface'); }
        return __reflect('is_a', $this->name, $c['name']);
    }
    public function getExtension(): ?ReflectionExtension { return $this->__c['ext'] === false ? null : new ReflectionExtension($this->__c['ext']); }
    public function getExtensionName(): string|false { return $this->__c['ext']; }
    public function inNamespace(): bool { return $this->__c['ns'] !== ''; }
    public function getNamespaceName(): string { return $this->__c['ns']; }
    public function getShortName(): string { return $this->__c['short']; }
    public function getAttributes(?string $name = null, int $flags = 0): array { return Reflection::__attrs($this->__c['attrs'], $name, $flags, 'ReflectionClass'); }
}

class ReflectionObject extends ReflectionClass {
    public function __construct(object $object) { parent::__construct($object); }
}

class ReflectionEnum extends ReflectionClass {
    public function __construct(object|string $objectOrClass) {
        parent::__construct($objectOrClass);
        if ($this->__c['kind'] !== 'enum') { throw new ReflectionException('Class "' . $this->name . '" is not an enum', -1); }
    }
    public function hasCase(string $name): bool { return in_array($name, $this->__c['cases'], true); }
    public function getCase(string $name): ReflectionEnumUnitCase {
        if (!$this->hasCase($name)) {
            if ($this->hasConstant($name)) { throw new ReflectionException($this->name . '::' . $name . ' is not a case'); }
            throw new ReflectionException('Case ' . $this->name . '::' . $name . ' does not exist');
        }
        return $this->__c['backing'] === null ? new ReflectionEnumUnitCase($this->name, $name) : new ReflectionEnumBackedCase($this->name, $name);
    }
    public function getCases(): array { $o = []; foreach ($this->__c['cases'] as $c) { $o[] = $this->getCase($c); } return $o; }
    public function isBacked(): bool { return $this->__c['backing'] !== null; }
    public function getBackingType(): ?ReflectionNamedType {
        $b = $this->__c['backing'];
        return $b === null ? null : ReflectionNamedType::__of(['kind' => 'named', 'name' => $b, 'nullable' => false, 'builtin' => true]);
    }
}

class ReflectionProperty implements Reflector {
    private function __clone(): void { throw new ReflectionException('Cannot clone object using __clone()'); }
    const IS_STATIC = 16;
    const IS_READONLY = 128;
    const IS_PUBLIC = 1;
    const IS_PROTECTED = 2;
    const IS_PRIVATE = 4;
    const IS_ABSTRACT = 64;
    const IS_PROTECTED_SET = 2048;
    const IS_PRIVATE_SET = 4096;
    const IS_VIRTUAL = 512;
    const IS_FINAL = 32;
    public string $name;
    public string $class;
    private $__i;
    // The reflected class (intern->ce): $class or one that inherits from it.
    private $__c;
    private static $__dyn = false;
    // One that get_properties() has beside the class's own.
    public static function __ofTable($object, $property) {
        self::$__dyn = true;
        try { return new ReflectionProperty($object, $property); } finally { self::$__dyn = false; }
    }
    public function __construct(object|string $class, string $property) {
        if (is_object($class)) {
            $obj = $class;
            $cn = __reflect('class_of', $class);
        } else {
            $obj = null;
            $c = __reflect('class', $class, true);
            if ($c === null) { throw new ReflectionException('Class "' . $class . '" does not exist'); }
            $cn = $c['name'];
        }
        $i = self::$__dyn ? null : __reflect('prop', $cn, $property);
        if ($i === null) {
            if ($obj !== null && in_array($property, __reflect('obj_props', $obj), true)) {
                $i = ['name' => $property, 'class' => $cn, 'static' => false, 'vis' => 1, 'modifiers' => 1, 'readonly' => false,
                      'promoted' => false, 'type' => null, 'hasDefault' => false, 'default' => null, 'doc' => false, 'attrs' => [], 'dynamic' => true];
            } else {
                throw new ReflectionException('Property ' . $cn . '::$' . $property . ' does not exist');
            }
        }
        $this->__i = $i;
        $this->__c = $cn;
        $this->name = $i['name'];
        $this->class = $i['class'];
    }
    public function __toString(): string { return $this->__str(''); }
    public function __str($indent): string {
        if (isset($this->__i['dynamic'])) { return $indent . 'Property [ <dynamic> public $' . $this->name . " ]\n"; }
        $m = $this->__i['modifiers'];
        $s = ($this->__i['doc'] !== false ? $indent . $this->__i['doc'] . "\n" : '') . $indent . 'Property [ ';
        if ($m & 64) { $s .= 'abstract '; }
        if ($m & 32) { $s .= 'final '; }
        $s .= ($m & 4) ? 'private ' : (($m & 2) ? 'protected ' : 'public ');
        if ($m & 4096) { $s .= 'private(set) '; } elseif ($m & 2048) { $s .= 'protected(set) '; }
        if ($m & 16) { $s .= 'static '; }
        if ($m & 128) { $s .= 'readonly '; }
        if ($m & 512) { $s .= 'virtual '; }
        if ($this->__i['type'] !== null) { $s .= Reflection::__tstr($this->__i['type']) . ' '; }
        $s .= '$' . $this->name;
        // (evaluated since this object was made?)
        if ($this->__i['pending'] && isset($this->__i['defaultAst'])) { $this->__i = __reflect('prop', $this->class, $this->name) ?? $this->__i; }
        if ($this->__i['hasDefault']) { $s .= ' = ' . ($this->__i['defaultAst'] ?? Reflection::__fmt($this->__i['pending'] ? $this->getDefaultValue() : $this->__i['default'])); }
        $hooks = $this->__i['hooks'] ?? [];
        if ($hooks !== []) {
            $s .= ' {';
            foreach (['get', 'set'] as $k) {
                if (in_array($k, $hooks, true)) { $s .= (ReflectionMethod::__hook($this->class, $this->name, $k)->isFinal() ? ' final ' : ' ') . $k . ';'; }
            }
            $s .= ' }';
        }
        return $s . " ]\n";
    }
    public function __dynamic(): bool { return isset($this->__i['dynamic']); }
    public function getName(): string { return $this->name; }
    public function getMangledName(): string {
        $v = $this->__i['vis'];
        if ($v === 4) { return "\0" . $this->class . "\0" . $this->name; }
        if ($v === 2) { return "\0*\0" . $this->name; }
        return $this->name;
    }
    public function getValue(?object $object = null): mixed {
        if ($this->__i['static']) {
            $all = __reflect('static_props', $this->class);
            if (!array_key_exists($this->name, $all)) {
                throw new Error('Typed static property ' . $this->class . '::$' . $this->name . ' must not be accessed before initialization');
            }
            return $all[$this->name];
        }
        if ($object === null) { throw new TypeError('ReflectionProperty::getValue(): Argument #1 ($object) must be provided for instance properties'); }
        if (!($object instanceof $this->class)) { throw new ReflectionException('Given object is not an instance of the class this property was declared in'); }
        // read_property: an unset() typed slot goes to __get().
        return __reflect_get_prop($object, $this->name, $this->class);
    }
    public function setValue(mixed $objectOrValue, mixed $value = null): void {
        if ($this->__i['static']) {
            if (func_num_args() === 1) {
                __reflect('deprecated', 'Calling ReflectionProperty::setValue() with a single argument is deprecated');
                $value = $objectOrValue;
            } elseif ($objectOrValue !== null && !is_object($objectOrValue)) {
                __reflect('deprecated', 'Calling ReflectionProperty::setValue() with a 1st argument which is not null or an object is deprecated');
            }
            __reflect('set_static', $this->class, $this->name, $value, true);
            return;
        }
        if (func_num_args() < 2) { throw new ArgumentCountError('ReflectionProperty::setValue() expects exactly 2 arguments, ' . func_num_args() . ' given'); }
        if (!is_object($objectOrValue)) { __zpp_arg('ReflectionProperty::setValue', 1, 'objectOrValue', 'object', $objectOrValue); }
        if (!($objectOrValue instanceof $this->__c)) { __reflect('deprecated', 'Calling ReflectionProperty::setValue() with a given object that is not an instance of the class this property was declared in is deprecated'); }
        // zend_update_property_ex writes from the reflected class, which may
        // be a child of the one that may set the property.
        if (($this->__i['modifiers'] & (4096 | 128)) === 4096 && $this->__c !== $this->class) {
            throw new Error('Cannot modify private(set) property ' . $this->class . '::$' . $this->name . ' from scope ' . $this->__c);
        }
        __reflect_set_prop($objectOrValue, $this->name, $value, $this->class);
    }
    public function getRawValue(object $object): mixed {
        if (!($object instanceof $this->__c)) { throw new ReflectionException('Given object is not an instance of the class this property was declared in'); }
        if (__reflect('static_in', $this->__c, $this->name, $object)) { throw new ReflectionException('May not use getRawValue on static properties'); }
        return __reflect('raw_get', $object, $this->class, $this->name);
    }
    public function setRawValue(object $object, mixed $value): void {
        if (!($object instanceof $this->__c)) { __reflect('deprecated', 'Calling ReflectionProperty::setRawValue() with a given object that is not an instance of the class this property was declared in is deprecated'); }
        if (__reflect('static_in', $this->__c, $this->name, $object)) { throw new ReflectionException('May not use setRawValue on static properties'); }
        __reflect('raw_set', $object, $this->class, $this->name, $value);
    }
    public function setRawValueWithoutLazyInitialization($object, mixed $value): void {
        if (!($object instanceof $this->__c)) { __zpp_arg('ReflectionProperty::setRawValueWithoutLazyInitialization', 1, 'object', $this->__c, $object); }
        __reflect('eager_check', $this->__c, $this->name, $object, 'setRawValueWithoutLazyInitialization');
        __reflect('lazy_prop', 'set', $object, $this->class, $this->name, $value);
    }
    public function skipLazyInitialization($object): void {
        if (!($object instanceof $this->__c)) { __zpp_arg('ReflectionProperty::skipLazyInitialization', 1, 'object', $this->__c, $object); }
        __reflect('eager_check', $this->__c, $this->name, $object, 'skipLazyInitialization');
        __reflect('lazy_prop', 'skip', $object, $this->class, $this->name);
    }
    public function isLazy($object): bool {
        if (!($object instanceof $this->__c)) { __zpp_arg('ReflectionProperty::isLazy', 1, 'object', $this->__c, $object); }
        return __reflect('lazy_prop', 'is', $object, $this->class, $this->name);
    }
    public function isInitialized(?object $object = null): bool {
        if ($this->__i['static']) { return array_key_exists($this->name, __reflect('static_props', $this->class)); }
        if ($object === null) { throw new TypeError('ReflectionProperty::isInitialized(): Argument #1 ($object) must be provided for instance properties'); }
        if (!($object instanceof $this->class)) { throw new ReflectionException('Given object is not an instance of the class this property was declared in'); }
        return __reflect('is_init', $object, $this->class, $this->name);
    }
    public function isReadable(?string $scope, ?object $object = null): bool { return __reflect('readable', $this->__c, $this->name, $object, $scope); }
    public function isWritable(?string $scope, ?object $object = null): bool { return __reflect('writable', $this->__c, $this->name, $object, $scope); }
    public function isPublic(): bool { return $this->__i['vis'] === 1; }
    public function isPrivate(): bool { return $this->__i['vis'] === 4; }
    public function isProtected(): bool { return $this->__i['vis'] === 2; }
    public function isPrivateSet(): bool { return ($this->__i['modifiers'] & 4096) !== 0; }
    public function isProtectedSet(): bool { return ($this->__i['modifiers'] & 2048) !== 0; }
    public function isStatic(): bool { return $this->__i['static']; }
    public function isReadOnly(): bool { return $this->__i['readonly']; }
    public function isDefault(): bool { return !isset($this->__i['dynamic']); }
    public function isDynamic(): bool { return isset($this->__i['dynamic']); }
    public function isAbstract(): bool { return ($this->__i['modifiers'] & 64) !== 0; }
    public function isVirtual(): bool { return ($this->__i['modifiers'] & 512) !== 0; }
    public function isPromoted(): bool { return $this->__i['promoted']; }
    public function getModifiers(): int { return $this->__i['modifiers']; }
    public function getDeclaringClass(): ReflectionClass { return Reflection::__class($this->class); }
    public function getDocComment(): string|false { return $this->__i['doc']; }
    #[\Deprecated(since: '8.5', message: "as it has no effect since PHP 8.1")]
    public function setAccessible(bool $accessible): void {}
    public function getType(): ?ReflectionType { return Reflection::__type($this->__i['type']); }
    public function getSettableType(): ?ReflectionType { return Reflection::__type(array_key_exists('settable', $this->__i) ? $this->__i['settable'] : $this->__i['type']); }
    public function hasType(): bool { return $this->__i['type'] !== null; }
    public function hasDefaultValue(): bool { return $this->__i['hasDefault']; }
    public function getDefaultValue(): mixed {
        if (!$this->__i['hasDefault']) {
            __reflect('deprecated', 'ReflectionProperty::getDefaultValue() for a property without a default value is deprecated, use ReflectionProperty::hasDefaultValue() to check if the default value exists');
            return null;
        }
        if ($this->__i['pending']) { return __reflect('prop_default', $this->class, $this->name); }
        return $this->__i['default'];
    }
    public function getAttributes(?string $name = null, int $flags = 0): array { return Reflection::__attrs($this->__i['attrs'], $name, $flags, 'ReflectionProperty'); }
    public function hasHooks(): bool { return ($this->__i['hooks'] ?? []) !== []; }
    public function getHooks(): array {
        $o = [];
        foreach ($this->__i['hooks'] ?? [] as $k) { $o[$k] = ReflectionMethod::__hook($this->class, $this->name, $k); }
        return $o;
    }
    public function hasHook(PropertyHookType $type): bool { return in_array($type->value, $this->__i['hooks'] ?? [], true); }
    public function getHook(PropertyHookType $type): ?ReflectionMethod {
        if (!in_array($type->value, $this->__i['hooks'] ?? [], true)) { return null; }
        return ReflectionMethod::__hook($this->class, $this->name, $type->value);
    }
    public function isFinal(): bool { return ($this->__i['modifiers'] & 32) !== 0; }
}

enum PropertyHookType: string {
    case Get = 'get';
    case Set = 'set';
}

class ReflectionClassConstant implements Reflector {
    private function __clone(): void { throw new ReflectionException('Cannot clone object using __clone()'); }
    const IS_PUBLIC = 1;
    const IS_PROTECTED = 2;
    const IS_PRIVATE = 4;
    const IS_FINAL = 32;
    public string $name;
    public string $class;
    protected $__i;
    public function __construct(object|string $class, string $constant) {
        $cn = is_object($class) ? __reflect('class_of', $class) : $class;
        $c = __reflect('class', $cn, true);
        if ($c === null) { throw new ReflectionException('Class "' . $cn . '" does not exist'); }
        $i = __reflect('const', $c['name'], $constant);
        if ($i === null) { throw new ReflectionException('Constant ' . $c['name'] . '::' . $constant . ' does not exist'); }
        $this->__i = $i;
        $this->name = $i['name'];
        $this->class = $i['class'];
    }
    public function __toString(): string { return $this->__str(''); }
    /** php_reflection.c _class_const_string. */
    public function __str($indent) {
        $i = $this->__i;
        $v = $this->__value();
        $m = $i['modifiers'];
        $s = $i['doc'] !== false ? $indent . $i['doc'] . "\n" : '';
        $type = ($i['type'] ?? null) !== null ? Reflection::__tstr($i['type']) : match (true) {
            is_null($v) => 'null', is_bool($v) => 'bool', is_int($v) => 'int', is_float($v) => 'float',
            is_string($v) => 'string', is_array($v) => 'array', default => get_class($v) };
        $s .= $indent . 'Constant [ ' . (($m & 32) ? 'final ' : '') . (($m & 4) ? 'private' : (($m & 2) ? 'protected' : 'public')) . ' ' . $type . ' ' . $this->name . ' ] { ';
        $s .= is_array($v) ? 'Array' : (is_object($v) ? 'Object' : (is_bool($v) ? ($v ? 'true' : 'false') : (is_float($v) && is_nan($v) ? 'NAN' : (string) $v)));
        return $s . " }\n";
    }
    /** php_reflection.c _enum_case_string. */
    public function __case($indent) {
        $i = $this->__i;
        $s = $i['doc'] !== false ? $indent . $i['doc'] . "\n" : '';
        $s .= $indent . 'Case ' . $this->name;
        $v = $this->__value();
        if ($v instanceof BackedEnum) { $s .= ' = ' . $v->value; }
        return $s . "\n";
    }
    public function getName(): string { return $this->name; }
    public function getValue(): mixed { return $this->__value(); }
    /** zend_update_class_constant: evaluated on first use. */
    protected function __value(): mixed { return __reflect('const_value', $this->__i['of'], $this->name); }
    public function isPublic(): bool { return $this->__i['vis'] === 1; }
    public function isPrivate(): bool { return $this->__i['vis'] === 4; }
    public function isProtected(): bool { return $this->__i['vis'] === 2; }
    public function isFinal(): bool { return $this->__i['final']; }
    public function getModifiers(): int { return $this->__i['modifiers']; }
    public function getDeclaringClass(): ReflectionClass { return Reflection::__class($this->class); }
    public function getDocComment(): string|false { return $this->__i['doc']; }
    public function getAttributes(?string $name = null, int $flags = 0): array { return Reflection::__attrs($this->__deprecation(), $name, $flags, 'ReflectionClassConstant'); }
    private function __deprecation(): array { return $this->__i['attrs'] ?: Reflection::__internal(__reflect_ext('deprecated_class_constant', $this->class . '::' . $this->name), 16); }
    public function isEnumCase(): bool { return $this->__i['case']; }
    public function isDeprecated(): bool { return Reflection::__deprecated($this->__deprecation()); }
    public function hasType(): bool { return $this->__i['type'] !== null; }
    public function getType(): ?ReflectionType { return Reflection::__type($this->__i['type']); }
}

class ReflectionEnumUnitCase extends ReflectionClassConstant {
    public function __construct(object|string $class, string $constant) {
        parent::__construct($class, $constant);
        if (!$this->__i['case']) { throw new ReflectionException('Constant ' . $this->class . '::' . $constant . ' is not a case'); }
    }
    public function getEnum(): ReflectionEnum { return new ReflectionEnum($this->class); }
    public function getValue(): UnitEnum { return $this->__value(); }
}

class ReflectionEnumBackedCase extends ReflectionEnumUnitCase {
    public function __construct(object|string $class, string $constant) {
        parent::__construct($class, $constant);
        if (!__reflect('is_a', $this->class, 'BackedEnum')) { throw new ReflectionException('Enum case ' . $this->class . '::' . $this->name . ' is not a backed case'); }
    }
    public function getBackingValue(): int|string { return $this->__value()->value; }
}

class ReflectionConstant implements Reflector {
    public string $name;
    public function __construct(string $name) {
        // zend_get_constant_ptr: no class constant.
        $n = ($name[0] ?? '') === '\\' ? substr($name, 1) : $name;
        if (($n[0] ?? '') === '\\' || str_contains($n, '::') || !defined($n)) { throw new ReflectionException('Constant "' . $name . '" does not exist'); }
        $this->name = $name;
        $this->__n = __reflect('gconst', $n)[2];
    }
    private $__n;
    public function getName(): string { return $this->__n; }
    public function inNamespace(): bool { return str_contains($this->__n, '\\'); }
    public function getNamespaceName(): string { $p = strrpos($this->__n, '\\'); return $p === false ? '' : substr($this->__n, 0, $p); }
    public function getShortName(): string { $p = strrpos($this->__n, '\\'); return $p === false ? $this->__n : substr($this->__n, $p + 1); }
    public function getValue(): mixed { return __reflect('gconst', $this->__n)[0]; }
    public function isDeprecated(): bool { return in_array('deprecated', __reflect('gconst', $this->__n)[1], true); }
    public function getFileName(): string|false { return __reflect('gconst', $this->__n)[3]; }
    public function getExtension(): ?ReflectionExtension { $e = $this->getExtensionName(); return $e === false ? null : new ReflectionExtension($e); }
    public function getExtensionName(): string|false { return __reflect_ext('constant_module', $this->__n)[0] ?? false; }
    public function getAttributes(?string $name = null, int $flags = 0): array { return Reflection::__attrs(__reflect('gconst_attrs', $this->__n) ?: Reflection::__internal(__reflect_ext('deprecated_constant', $this->__n), 64), $name, $flags, static::class); }
    /** php_reflection.c _const_string. */
    public function __toString(): string {
        [$v, $fl] = __reflect('gconst', $this->__n);
        return 'Constant [ ' . ($fl ? '<' . implode(', ', $fl) . '> ' : '') . (is_object($v) ? 'object' : (is_resource($v) || gettype($v) === 'resource (closed)' ? 'resource' : get_debug_type($v))) . ' ' . $this->__n . ' ] { '
            . (is_array($v) ? 'Array' : (is_bool($v) ? ($v ? 'true' : 'false') : (is_float($v) && is_nan($v) ? 'NAN' : (string) $v))) . " }\n";
    }
}

final class ReflectionReference {
    private function __clone(): void { throw new ReflectionException('Cannot clone object using __clone()'); }
    private $__id;
    private function __construct() { throw new ReflectionException('Cannot directly instantiate ReflectionReference. Use ReflectionReference::fromArrayElement() instead'); }
    public static function fromArrayElement(array $array, int|string $key): ?ReflectionReference {
        if (!array_key_exists($key, $array)) { throw new ReflectionException('Array key not found'); }
        $id = __reflect('ref_id', $array, $key);
        if ($id === null) { return null; }
        $r = __reflect_new_instance_noctor('ReflectionReference'); $r->__id = $id;
        return $r;
    }
    public function getId(): string { return $this->__id; }
}

final class ReflectionGenerator {
    private $__g;
    public function __construct(Generator $generator) { $this->__g = $generator; }
    private function __op($op, $opts = 0) {
        if (__reflect('gen', 'closed', $this->__g)) { throw new ReflectionException('Cannot fetch information from a closed Generator'); }
        return __reflect('gen', $op, $this->__g, $opts);
    }
    public function getExecutingLine(): int { return $this->__op('line'); }
    public function getExecutingFile(): string { return $this->__op('file'); }
    public function getTrace(int $options = DEBUG_BACKTRACE_PROVIDE_OBJECT): array { return $this->__op('trace', $options); }
    public function getFunction(): ReflectionFunctionAbstract {
        $f = __reflect('gen', 'fn', $this->__g);
        if (isset($f['closure'])) { return new ReflectionFunction($f['closure']); }
        if (isset($f['class'])) { return new ReflectionMethod($f['class'], $f['name']); }
        return new ReflectionFunction($f['name']);
    }
    public function getThis(): ?object { return $this->__op('this'); }
    public function getExecutingGenerator(): Generator { return $this->__op('current'); }
    public function isClosed(): bool { return __reflect('gen', 'closed', $this->__g); }
}

final class ReflectionFiber {
    private $__f;
    public function __construct(Fiber $fiber) { $this->__f = $fiber; }
    public function getFiber(): Fiber { return $this->__f; }
    public function getExecutingFile(): ?string { return __fiber(13, $this->__f); }
    public function getExecutingLine(): ?int { return __fiber(12, $this->__f); }
    public function getCallable(): callable { return __fiber(14, $this->__f); }
    public function getTrace(int $options = DEBUG_BACKTRACE_PROVIDE_OBJECT): array { return __fiber(11, $this->__f, $options); }
}

class ReflectionExtension implements Reflector {
    private function __clone(): void { throw new ReflectionException('Cannot clone object using __clone()'); }
    public string $name;
    public function __construct(string $name) {
        if (!extension_loaded($name)) { throw new ReflectionException('Extension "' . $name . '" does not exist'); }
        foreach (get_loaded_extensions() as $e) { if (strcasecmp($e, $name) === 0) { $name = $e; break; } }
        $this->name = $name;
    }
    public function getName(): string { return $this->name; }
    public function getVersion(): ?string { $v = phpversion($this->name); return $v === false ? null : $v; }
    // The zend_module_dep lists of php-src's modules (rhp's reported ones).
    private static function __deps(): array { return [
        'mbstring' => ['pcre' => 'Required'], 'SPL' => ['json' => 'Required'], 'uri' => ['lexbor' => 'Required'], 'sodium' => ['standard' => 'Required'],
        'standard' => ['random' => 'Required', 'uri' => 'Required', 'session' => 'Optional'], 'libxml' => ['standard' => 'Required'],
        'PDO' => ['spl' => 'Required'], 'pdo_sqlite' => ['pdo' => 'Required'],
        'mysqlnd' => ['standard' => 'Required'], 'mysqli' => ['spl' => 'Required', 'mysqlnd' => 'Required'],
        'pdo_pgsql' => ['pdo' => 'Required'], 'pgsql' => ['pcre' => 'Required'],
        'pdo_mysql' => ['pdo' => 'Required', 'mysqlnd' => 'Required'],
        'Phar' => ['apc' => 'Optional', 'bz2' => 'Optional', 'openssl' => 'Optional', 'zlib' => 'Optional', 'standard' => 'Optional', 'hash' => 'Required', 'spl' => 'Required'],
        'SimpleXML' => ['libxml' => 'Required', 'spl' => 'Required'],
        'dom' => ['libxml' => 'Required', 'lexbor' => 'Required', 'domxml' => 'Conflicts'],
        'xml' => ['libxml' => 'Required'], 'xmlreader' => ['dom' => 'Required', 'libxml' => 'Required'],
        'xmlwriter' => ['libxml' => 'Required'], 'zip' => ['pcre' => 'Required'],
        'soap' => ['date' => 'Required', 'libxml' => 'Required', 'session' => 'Optional'],
        'xsl' => ['libxml' => 'Required', 'dom' => 'Required'],
        'exif' => ['standard' => 'Required', 'mbstring' => 'Optional'],
    ]; }
    public function info(): void { __reflect_ext('info', $this->name); }
    public function getClasses(): array {
        $o = [];
        foreach (__reflect('ext_classes', $this->name) as $c) { $o[$c] = Reflection::__class($c); }
        return $o;
    }
    public function getClassNames(): array { return __reflect('ext_classes', $this->name); }
    public function getConstants(): array {
        $c = __reflect_ext('constants', $this->name);
        // php-cli registers these per request, for a script or -r code.
        foreach (['STDIN', 'STDOUT', 'STDERR', 'PHP_CLI_PROCESS_TITLE'] as $n) {
            if (!defined($n)) { unset($c[$n]); }
        }
        return $c;
    }
    public function getFunctions(): array {
        $o = [];
        foreach (get_extension_funcs($this->name) ?: [] as $f) { $r = new ReflectionFunction($f); $o[$r->name] = $r; }
        return $o;
    }
    public function getINIEntries(): array { return __reflect_ext('ini', $this->name); }
    public function getDependencies(): array { return self::__deps()[$this->name] ?? []; }
    public function isPersistent(): bool { return true; }
    public function isTemporary(): bool { return false; }
    /** php_reflection.c _extension_string; the number is the module's place in the list (php's module_number). */
    public function __toString(): string {
        $n = $this->name;
        $s = 'Extension [ <persistent> extension #' . array_search($n, get_loaded_extensions(), true) . ' ' . $n . ' version ' . ($this->getVersion() ?? '<no_version>') . " ] {\n";
        if ($deps = $this->getDependencies()) {
            $s .= "\n  - Dependencies {\n";
            foreach ($deps as $d => $kind) { $s .= '    Dependency [ ' . $d . ' (' . $kind . ") ]\n"; }
            $s .= "  }\n";
        }
        if ($ini = __reflect_ext('ini_rows', $n)) {
            $s .= "\n  - INI {\n";
            foreach ($ini as $k => $row) {
                $access = $row[0];
                $may = $access === INI_ALL ? 'ALL' : implode(',', array_filter([$access & INI_USER ? 'USER' : '', $access & INI_PERDIR ? 'PERDIR' : '', $access & INI_SYSTEM ? 'SYSTEM' : '']));
                $s .= '    Entry [ ' . $k . ' <' . $may . "> ]\n      Current = '" . $row[1] . "'\n";
                if (isset($row[2])) { $s .= "      Default = '" . $row[2] . "'\n"; }
                $s .= "    }\n";
            }
            $s .= "  }\n";
        }
        if ($names = array_keys($this->getConstants())) {
            $s .= "\n  - Constants [" . count($names) . "] {\n";
            foreach ($names as $k) { $s .= '    ' . new ReflectionConstant($k); }
            $s .= "  }\n";
        }
        if ($functions = $this->getFunctions()) {
            $s .= "\n  - Functions {\n";
            foreach ($functions as $f) { $s .= $f->__str(null, '    '); }
            unset($f);
            Reflection::__free($functions);
            $s .= "  }\n";
        }
        if ($classes = $this->getClasses()) {
            $s .= "\n  - Classes [" . count($classes) . '] {';
            foreach ($classes as $c) { $s .= "\n" . $c->__str('    '); }
            unset($c);
            Reflection::__free($classes);
            $s .= "  }\n";
        }
        return $s . "}\n";
    }
}

/** php's zend_extension list: rhp reports Zend OPcache only. */
class ReflectionZendExtension implements Reflector {
    private function __clone(): void { throw new ReflectionException('Cannot clone object using __clone()'); }
    public string $name;
    private $__e;
    public function __construct(string $name) {
        if ($name !== 'Zend OPcache') { throw new ReflectionException('Zend Extension "' . $name . '" does not exist'); }
        $this->__e = ['Zend OPcache', PHP_VERSION, 'Zend by Perforce', 'https://www.zend.com/', 'Copyright ©'];
        $this->name = $name;
    }
    /** php_reflection.c _zend_extension_string. */
    public function __toString(): string {
        [$n, $v, $a, $u, $c] = $this->__e;
        return "Zend Extension [ $n $v $c by $a <$u> ]\n";
    }
    public function getName(): string { return $this->__e[0]; }
    public function getVersion(): string { return $this->__e[1]; }
    public function getAuthor(): string { return $this->__e[2]; }
    public function getURL(): string { return $this->__e[3]; }
    public function getCopyright(): string { return $this->__e[4]; }
}
