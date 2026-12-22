<?php
// php cleans an SPKAC as a C string but keeps counting its whole length.
set_error_handler(function ($n, $m) { echo "[$m]\n"; return true; });
foreach (['', "\n", "\0", "\n\0", "SPKAC=\0"] as $s) {
    var_dump(openssl_spki_verify($s), openssl_spki_export($s), openssl_spki_export_challenge($s));
}
