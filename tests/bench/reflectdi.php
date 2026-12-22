<?php
// Autowiring in the style of Symfony's and Nette's containers: list a
// class's methods and properties, read parameter types and attributes.
#[Attribute]
final class Tag { public function __construct(public string $name = '') {} }
interface Handler {}
final class Logger { public function __construct(private string $path = '/tmp', private int $level = 3) {} }
abstract class Base implements Handler {
    protected ?Logger $log = null;
    public function setLogger(?Logger $log): void { $this->log = $log; }
    public function boot(): void {}
}
#[Tag('svc')]
final class Service extends Base {
    public const A = 1;
    private array $items = [];
    public function __construct(private Logger $logger, private int|string $id = 5, private ?Handler $next = null) {}
    #[Tag('m')]
    public function handle(array $a, string ...$rest): ?array { return $a; }
    public static function make(): static { return new static(new Logger()); }
}
$t = 0;
for ($i = 0; $i < 6000; $i++) {
    $r = new ReflectionClass(Service::class);
    foreach ($r->getConstructor()->getParameters() as $p) {
        $type = $p->getType();
        $t += $type instanceof ReflectionNamedType ? strlen($type->getName()) : count($type->getTypes());
        if ($p->isDefaultValueAvailable()) { $t += (int) $p->getDefaultValue(); }
    }
    foreach ($r->getMethods() as $m) {
        $t += $m->isPublic() ? $m->getNumberOfParameters() : 0;
        foreach ($m->getAttributes(Tag::class) as $a) { $t += strlen($a->newInstance()->name); }
    }
    foreach ($r->getProperties() as $p) { $t += strlen((string) $p->getType()); }
    for ($c = $r; $c !== false; $c = $c->getParentClass()) { $t += $c->implementsInterface(Handler::class) ? 1 : 0; }
}
echo $t, "\n";
