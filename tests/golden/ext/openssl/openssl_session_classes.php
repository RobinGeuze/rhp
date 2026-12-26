<?php
// Openssl\Session, Openssl\Psk and Openssl\OpensslException.
use Openssl\{OpensslException, Psk, Session};

function attempt(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}

// a TLS 1.2 session with a ticket
$pem = <<<'PEM'
-----BEGIN SSL SESSION PARAMETERS-----
MIIBPQIBAQICAwMEAgCoBCBjJX/puTB0s92SOY/xW6M8NwMyX5Jbn96SoU+g6UT6
0wQwKLlQCEaYseBOFAEl8WoCLza1r7u2iVfqEBCWys10RAA5Hy+sKS8TH3GCRjnB
OSm6oQYCBGsuTAyiBAICHCCkAgQAqAQEAm1lqQQCAgEsqoGzBIGwbXDlKFkpDj7c
QDHplIN5/uhzR9ZBFZIJGOEBpuf1a0ti4Hb1FomCYMOcvxecH6aUai7XVK9o/+b4
O3a65awz7LUCyZZp++Ff4RR82zfB+Y3f2GUUmqabxh275IRoUAaNGUdh2LEFIEb/
3+DzajKOAtj/EuUK9y0Ux1H5bxS6/keEmyHVy6eyGU4P/GCHS4Ufsh3E+xPCZGPa
QnezZyRozvo9mcrsMpTzZlxdd7Q/hTKtAwIBAbMDAgEA
-----END SSL SESSION PARAMETERS-----

PEM;
$s12 = Session::import($pem);
var_dump(bin2hex($s12->id), $s12->export() === $pem);
var_dump($s12->isResumable(), $s12->getTimeout(), $s12->getCreatedAt(), $s12->getProtocol(),
    $s12->getCipher(), $s12->hasTicket(), $s12->getTicketLifetimeHint());
var_dump($pem === $s12->export(OPENSSL_ENCODING_PEM));
var_dump(Session::import($pem)->export(OPENSSL_ENCODING_DER) === $s12->export(OPENSSL_ENCODING_DER));
var_dump(array_keys($s12->__serialize()), $s12->__serialize()['pem'] === $pem);
$copy = unserialize(serialize($s12));
var_dump($copy->id === $s12->id, $copy->export() === $pem, count((array) $copy), get_object_vars($copy) === ['id' => $copy->id]);
attempt(fn() => $s12->export(1));
attempt(fn() => $s12->export(7));
attempt(fn() => $s12->__unserialize(['pem' => $pem]));
attempt(fn() => clone $s12);
attempt(fn() => $s12 == $copy);
attempt(fn() => $s12->id = 'x');
attempt(function () use ($s12) { $s12->other = 1; });

echo "-- refused\n";
attempt(fn() => new Session);
attempt(fn() => (new ReflectionClass(Session::class))->newInstanceWithoutConstructor()->getTimeout());
attempt(fn() => (new ReflectionClass(Session::class))->newInstanceWithoutConstructor()->id);
attempt(fn() => serialize((new ReflectionClass(Session::class))->newInstanceWithoutConstructor()));
attempt(fn() => Session::import('nonsense'));
attempt(fn() => Session::import('nonsense', OPENSSL_ENCODING_DER));
attempt(fn() => Session::import('', OPENSSL_ENCODING_DER));
attempt(fn() => Session::import('x', OPENSSL_ENCODING_SMIME));
attempt(fn() => unserialize('O:15:"Openssl\Session":0:{}'));
attempt(fn() => unserialize('O:15:"Openssl\Session":1:{s:3:"pem";i:1;}'));
attempt(fn() => unserialize('O:15:"Openssl\Session":1:{s:3:"pem";s:1:"x";}'));

echo "-- Psk\n";
var_dump(new Psk('key', 'me'), new Psk('key'));
var_dump(Psk::MAX_PSK_LEN, Psk::MAX_IDENTITY_LEN);
attempt(fn() => new Psk(''));
attempt(fn() => new Psk(str_repeat('k', 257)));
attempt(fn() => strlen((new Psk(str_repeat('k', 256), str_repeat('i', 128)))->identity));
attempt(fn() => new Psk('k', str_repeat('i', 129)));
attempt(fn() => new Psk('k', ''));
attempt(fn() => new Psk(psk: 'k', identity: 'named'));
$p = new Psk('k', 'i');
attempt(fn() => $p->psk = 'other');
attempt(fn() => $p->__construct('other'));
attempt(fn() => clone $p == $p);
attempt(fn() => unserialize(serialize($p)) == $p);

echo "-- reflection\n";
foreach ([Session::class, Psk::class, OpensslException::class] as $c) {
    $r = new ReflectionClass($c);
    var_dump($r->getName(), $r->isFinal(), $r->isInstantiable(), $r->isCloneable(), $r->getParentClass() ? $r->getParentClass()->name : null);
    echo implode(' ', array_map(fn($m) => $m->name, $r->getMethods())) , "\n";
}
