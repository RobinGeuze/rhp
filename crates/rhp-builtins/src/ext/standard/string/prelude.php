
#[\Deprecated(since: '8.2', message: 'visit the php.net documentation for various alternatives')]
function utf8_encode(string $string): string {
    return mb_convert_encoding($string, 'UTF-8', 'ISO-8859-1');
}
#[\Deprecated(since: '8.2', message: 'visit the php.net documentation for various alternatives')]
function utf8_decode(string $string): string {
    return mb_convert_encoding($string, 'ISO-8859-1', 'UTF-8');
}
