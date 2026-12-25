namespace Uri\Rfc3986 {
    final class UriBuilder {
        private ?string $scheme = null;
        private ?string $userinfo = null;
        private ?string $host = null;
        private ?int $port = null;
        private string $path = "";
        private ?string $query = null;
        private ?string $fragment = null;

        public function reset(): static {
            $this->scheme = null;
            $this->userinfo = null;
            $this->host = null;
            $this->port = null;
            $this->path = "";
            $this->query = null;
            $this->fragment = null;
            return $this;
        }
        public function setScheme(?string $scheme): static { __uri_rfc3986_validate('scheme', $scheme); $this->scheme = $scheme; return $this; }
        public function setUserInfo(#[\SensitiveParameter] ?string $userInfo): static { __uri_rfc3986_validate('userinfo', $userInfo); $this->userinfo = $userInfo; return $this; }
        public function setHost(?string $host): static { __uri_rfc3986_validate('host', $host); $this->host = $host; return $this; }
        public function setPort(?int $port): static { __uri_rfc3986_validate('port', $port); $this->port = $port; return $this; }
        public function setPath(string $path): static { __uri_rfc3986_validate('path', $path); $this->path = $path; return $this; }
        public function setQuery(?string $query): static { __uri_rfc3986_validate('query', $query); $this->query = $query; return $this; }
        public function setFragment(?string $fragment): static { __uri_rfc3986_validate('fragment', $fragment); $this->fragment = $fragment; return $this; }
        public function build(?\Uri\Rfc3986\Uri $baseUrl = null): \Uri\Rfc3986\Uri {
            return __uri_rfc3986_build($baseUrl, $this->scheme, $this->userinfo, $this->host, $this->port, $this->path, $this->query, $this->fragment);
        }
    }

    final readonly class Uri {
        public static function parse(string $uri, ?\Uri\Rfc3986\Uri $baseUrl = null): ?static { return __uri_parse('Uri\Rfc3986\Uri', $uri, $baseUrl, false); }
        public function __construct(string $uri, ?\Uri\Rfc3986\Uri $baseUrl = null) { __uri_construct($this, $uri, $baseUrl); }
        public function getUriType(): ?\Uri\Rfc3986\UriType { return __uri_rfc3986('getUriType', $this); }
        public function getScheme(): ?string { return __uri_read($this, 'scheme', 'ascii'); }
        public function getRawScheme(): ?string { return __uri_read($this, 'scheme', 'raw'); }
        public function withScheme(?string $scheme): static { return __uri_with($this, 'scheme', $scheme); }
        public function getUserInfo(): ?string { return __uri_rfc3986('getUserInfo', $this, 'ascii'); }
        public function getRawUserInfo(): ?string { return __uri_rfc3986('getUserInfo', $this, 'raw'); }
        public function withUserInfo(#[\SensitiveParameter] ?string $userinfo): static { return __uri_rfc3986('withUserInfo', $this, $userinfo); }
        public function getUsername(): ?string { return __uri_read($this, 'username', 'ascii'); }
        public function getRawUsername(): ?string { return __uri_read($this, 'username', 'raw'); }
        public function getPassword(): ?string { return __uri_read($this, 'password', 'ascii'); }
        public function getRawPassword(): ?string { return __uri_read($this, 'password', 'raw'); }
        public function getHost(): ?string { return __uri_read($this, 'host', 'ascii'); }
        public function getRawHost(): ?string { return __uri_read($this, 'host', 'raw'); }
        public function getHostType(): ?\Uri\Rfc3986\UriHostType { return __uri_rfc3986('getHostType', $this); }
        public function withHost(?string $host): static { return __uri_with($this, 'host', $host); }
        public function getPort(): ?int { return __uri_read($this, 'port', 'raw'); }
        public function withPort(?int $port): static { return __uri_with($this, 'port', $port); }
        public function getPath(): string { return __uri_read($this, 'path', 'ascii'); }
        public function getRawPath(): string { return __uri_read($this, 'path', 'raw'); }
        public function withPath(string $path): static { return __uri_with($this, 'path', $path); }
        public function getQuery(): ?string { return __uri_read($this, 'query', 'ascii'); }
        public function getRawQuery(): ?string { return __uri_read($this, 'query', 'raw'); }
        public function withQuery(?string $query): static { return __uri_with($this, 'query', $query); }
        public function getFragment(): ?string { return __uri_read($this, 'fragment', 'ascii'); }
        public function getRawFragment(): ?string { return __uri_read($this, 'fragment', 'raw'); }
        public function withFragment(?string $fragment): static { return __uri_with($this, 'fragment', $fragment); }
        // The mode has no type and no enum default here: evaluating the
        // default would create the case's object, which php does not do.
        // Reflection reads php's signature; the helper checks the type.
        public function equals(\Uri\Rfc3986\Uri $uri, $comparisonMode = null): bool { return __uri_equals($this, $uri, $comparisonMode, func_num_args()); }
        public function toString(): string { return __uri_to_string($this, 'ascii'); }
        public function toRawString(): string { return __uri_to_string($this, 'raw'); }
        public function resolve(string $uri): static { return __uri_parse('Uri\Rfc3986\Uri', $uri, $this, true); }
        public function __serialize(): array { return [['uri' => __uri_to_string($this, 'raw')], []]; }
        public function __unserialize(array $data): void { __uri_unserialize($this, $data); }
        public function __debugInfo(): array { return __uri_debug_info($this); }
    }

    enum UriType {
        case AbsolutePathReference;
        case RelativePathReference;
        case NetworkPathReference;
        case Uri;
    }

    enum UriHostType {
        case IpV4;
        case IpV6;
        case IpVFuture;
        case RegisteredName;
    }
}
namespace Uri\WhatWg {
    enum UrlPercentEncodingMode {
        case Username;
        case Password;
        case OpaqueHost;
        case Path;
        case OpaquePath;
        case PathSegment;
        case Query;
        case SpecialQuery;
        case FormQuery;
        case Fragment;
    }
}
namespace Uri {
    enum UriComparisonMode {
        case IncludeFragment;
        case ExcludeFragment;
    }

    class UriException extends \Exception {}
    class UriError extends \Error {}
    class InvalidUriException extends \Uri\UriException {}
}
namespace Uri\WhatWg {
    class InvalidUrlException extends \Uri\InvalidUriException {
        public readonly array $errors;

        public function __construct(string $message = "", array $errors = [], int $code = 0, ?\Throwable $previous = null) {
            // zend_update_exception_properties
            if (func_num_args() > 0) { $this->message = $message; }
            if ($code) { $this->code = $code; }
            if ($previous) { $this->__setPrevious($previous); }
            __uri_check_validation_errors($errors);
            $this->errors = $errors;
        }
    }

    enum UrlHostType {
        case IpV4;
        case IpV6;
        case Domain;
        case Opaque;
        case Empty;
    }

    final readonly class UrlValidationError {
        public string $context;
        public \Uri\WhatWg\UrlValidationErrorType $type;
        public bool $failure;

        public function __construct(string $context, \Uri\WhatWg\UrlValidationErrorType $type, bool $failure) {
            $this->context = $context;
            $this->type = $type;
            $this->failure = $failure;
        }
    }

    enum UrlValidationErrorType {
        case DomainToAscii;
        case DomainToUnicode;
        case DomainInvalidCodePoint;
        case HostInvalidCodePoint;
        case Ipv4EmptyPart;
        case Ipv4TooManyParts;
        case Ipv4NonNumericPart;
        case Ipv4NonDecimalPart;
        case Ipv4OutOfRangePart;
        case Ipv6Unclosed;
        case Ipv6InvalidCompression;
        case Ipv6TooManyPieces;
        case Ipv6MultipleCompression;
        case Ipv6InvalidCodePoint;
        case Ipv6TooFewPieces;
        case Ipv4InIpv6TooManyPieces;
        case Ipv4InIpv6InvalidCodePoint;
        case Ipv4InIpv6OutOfRangePart;
        case Ipv4InIpv6TooFewParts;
        case InvalidUrlUnit;
        case SpecialSchemeMissingFollowingSolidus;
        case MissingSchemeNonRelativeUrl;
        case InvalidReverseSoldius;
        case InvalidCredentials;
        case HostMissing;
        case PortOutOfRange;
        case PortInvalid;
        case FileInvalidWindowsDriveLetter;
        case FileInvalidWindowsDriveLetterHost;
    }
}
