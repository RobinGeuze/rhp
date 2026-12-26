namespace Openssl {
    class OpensslException extends \Exception {}
    final class Psk {
        public const int MAX_PSK_LEN = 256;
        public const int MAX_IDENTITY_LEN = 128;
        public readonly string $psk;
        public readonly ?string $identity;
        public function __construct(string $psk, ?string $identity = null) {
            if ($psk === '') { throw new \ValueError('Openssl\Psk::__construct(): Argument #1 ($psk) must not be empty'); }
            if (\strlen($psk) > 256) { throw new \ValueError('Openssl\Psk::__construct(): Argument #1 ($psk) must not exceed 256 bytes'); }
            if ($identity !== null && \strlen($identity) > 128) { throw new \ValueError('Openssl\Psk::__construct(): Argument #2 ($identity) must not exceed 128 bytes'); }
            // (both are written, and both refused the second time)
            try { $this->psk = $psk; } finally { $this->identity = $identity; }
        }
    }
    final class Session {
        public readonly string $id;
        public function __construct() { throw new \Error("Cannot directly construct Openssl\\Session, use Openssl\\Session::import() or TLS session callbacks"); }
        public function export(int $format = OPENSSL_ENCODING_PEM): string { return __openssl_session('export', $this, $format); }
        public static function import(string $data, int $format = OPENSSL_ENCODING_PEM): Session { return __openssl_session('import', $data, $format); }
        public function isResumable(): bool { return __openssl_session('isResumable', $this); }
        public function getTimeout(): int { return __openssl_session('getTimeout', $this); }
        public function getCreatedAt(): int { return __openssl_session('getCreatedAt', $this); }
        public function getProtocol(): ?string { return __openssl_session('getProtocol', $this); }
        public function getCipher(): ?string { return __openssl_session('getCipher', $this); }
        public function hasTicket(): bool { return __openssl_session('hasTicket', $this); }
        public function getTicketLifetimeHint(): ?int { return __openssl_session('getTicketLifetimeHint', $this); }
        public function __serialize(): array { return __openssl_session('__serialize', $this); }
        public function __unserialize(array $data): void { __openssl_session('__unserialize', $this, $data); }
    }
}
namespace {
    final class OpenSSLCertificate {
        public function __construct() { throw new Error("Cannot directly construct OpenSSLCertificate, use openssl_x509_read() instead"); }
    }
    final class OpenSSLCertificateSigningRequest {
        public function __construct() { throw new Error("Cannot directly construct OpenSSLCertificateSigningRequest, use openssl_csr_new() instead"); }
    }
    final class OpenSSLAsymmetricKey {
        public function __construct() { throw new Error("Cannot directly construct OpenSSLAsymmetricKey, use openssl_pkey_new() instead"); }
    }
}
