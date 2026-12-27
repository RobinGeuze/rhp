class tidy {
    public ?string $errorBuffer = null;
    public ?string $value = null;
    public function __construct(?string $filename = null, array|string|null $config = null, ?string $encoding = null, bool $useIncludePath = false) { __tidy____construct($this, $filename, $config, $encoding, $useIncludePath); }
    public function getOpt(string $option): string|int|bool { return __tidy__getopt($this, $option); }
    public function cleanRepair(): bool { return __tidy__cleanrepair($this); }
    public function parseFile(string $filename, array|string|null $config = null, ?string $encoding = null, bool $useIncludePath = false): bool { return __tidy__parsefile($this, $filename, $config, $encoding, $useIncludePath); }
    public function parseString(string $string, array|string|null $config = null, ?string $encoding = null): bool { return __tidy__parsestring($this, $string, $config, $encoding); }
    public static function repairString(string $string, array|string|null $config = null, ?string $encoding = null): string|false { return __tidy__repairstring($string, $config, $encoding); }
    public static function repairFile(string $filename, array|string|null $config = null, ?string $encoding = null, bool $useIncludePath = false): string|false { return __tidy__repairfile($filename, $config, $encoding, $useIncludePath); }
    public function diagnose(): bool { return __tidy__diagnose($this); }
    public function getRelease(): string { return __tidy__getrelease($this); }
    public function getConfig(): array { return __tidy__getconfig($this); }
    public function getStatus(): int { return __tidy__getstatus($this); }
    public function getHtmlVer(): int { return __tidy__gethtmlver($this); }
    public function getOptDoc(string $option): string|false { return __tidy__getoptdoc($this, $option); }
    public function isXhtml(): bool { return __tidy__isxhtml($this); }
    public function isXml(): bool { return __tidy__isxml($this); }
    public function root(): ?tidyNode { return __tidy__root($this); }
    public function head(): ?tidyNode { return __tidy__head($this); }
    public function html(): ?tidyNode { return __tidy__html($this); }
    public function body(): ?tidyNode { return __tidy__body($this); }
}
final class tidyNode {
    public readonly string $value;
    public readonly string $name;
    public readonly int $type;
    public readonly int $line;
    public readonly int $column;
    public readonly bool $proprietary;
    public readonly ?int $id;
    public readonly ?array $attribute;
    public readonly ?array $child;
    private function __construct() { throw new Error('You should not create a tidyNode manually'); }
    public function hasChildren(): bool { return __tidynode__haschildren($this); }
    public function hasSiblings(): bool { return __tidynode__hassiblings($this); }
    public function isComment(): bool { return __tidynode__iscomment($this); }
    public function isHtml(): bool { return __tidynode__ishtml($this); }
    public function isText(): bool { return __tidynode__istext($this); }
    public function isJste(): bool { return __tidynode__isjste($this); }
    public function isAsp(): bool { return __tidynode__isasp($this); }
    public function isPhp(): bool { return __tidynode__isphp($this); }
    public function getParent(): ?tidyNode { return __tidynode__getparent($this); }
    public function getPreviousSibling(): ?tidyNode { return __tidynode__getprevioussibling($this); }
    public function getNextSibling(): ?tidyNode { return __tidynode__getnextsibling($this); }
}
