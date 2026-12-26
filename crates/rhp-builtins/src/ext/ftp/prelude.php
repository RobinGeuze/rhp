namespace FTP {
    final class Connection {
        public function __construct() { throw new \Error('Cannot directly construct FTP\Connection, use ftp_connect() or ftp_ssl_connect() instead'); }
    }
}
