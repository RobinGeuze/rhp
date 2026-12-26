<?php

namespace App\MessageHandler;

use App\Entity\Article;
use App\Message\Note;
use Doctrine\ORM\EntityManagerInterface;
use Symfony\Component\Messenger\Attribute\AsMessageHandler;

#[AsMessageHandler]
final class NoteHandler
{
    public function __construct(private EntityManagerInterface $em)
    {
    }
    public function __invoke(Note $n): void
    {
        if ($n->fail) {
            throw new \RuntimeException('no: '.$n->text);
        } $a = new Article($n->text);
        $a->at = new \DateTimeImmutable('2026-01-01');
        $this->em->persist($a);
        $this->em->flush();
    }
}
