<?php

namespace App\Controller;

use App\Entity\{Article, Kind, Remark, Tag};
use App\Message\Note;
use Doctrine\DBAL\Connection;
use Doctrine\DBAL\Exception\UniqueConstraintViolationException;
use Doctrine\ORM\EntityManagerInterface;
use Doctrine\ORM\Tools\Pagination\Paginator;
use Symfony\Bridge\Doctrine\Attribute\MapEntity;
use Symfony\Bundle\FrameworkBundle\Controller\AbstractController;
use Symfony\Component\HttpFoundation\{JsonResponse, Request, Response};
use Symfony\Component\Messenger\MessageBusInterface;
use Symfony\Component\Routing\Attribute\Route;

/** Routes that use the database (tests/apps/mysql/symfony-8.1/requests.toml). */
#[Route('/shop')]
final class ShopController extends AbstractController
{
    public function __construct(private EntityManagerInterface $em)
    {
    }

    private static function show(Article $a): array
    {
        return [
            'id' => $a->id, 'title' => $a->title, 'meta' => $a->meta, 'price' => $a->price, 'ratio' => $a->ratio, 'live' => $a->live,
            'big' => $a->big, 'at' => $a->at?->format(\DATE_ATOM), 'kind' => $a->kind, 'version' => $a->version,
            'data' => \is_resource($a->data) ? bin2hex(stream_get_contents($a->data)) : $a->data,
            'remarks' => $a->remarks->map(fn (Remark $r) => $r->text)->toArray(),
            'tags' => $a->tags->map(fn (Tag $t) => $t->name)->toArray(),
        ];
    }

    #[Route('/articles', methods: ['GET'])]
    public function list(Request $r): JsonResponse
    {
        $q = $this->em->createQuery('SELECT a, r FROM App\Entity\Article a LEFT JOIN a.remarks r ORDER BY a.id, r.id')
            ->setFirstResult($r->query->getInt('from'))->setMaxResults(2);
        $page = new Paginator($q);

        return $this->json(['total' => \count($page), 'items' => array_map(self::show(...), iterator_to_array($page))]);
    }

    #[Route('/articles', methods: ['POST'])]
    public function create(Request $r): JsonResponse
    {
        $a = new Article($r->request->getString('title'));
        $a->price = $r->request->getString('price', '1.5');
        $a->meta = $r->request->all('meta');
        $a->big = '18446744073709551615';
        $a->ratio = 1 / 3;
        $a->at = new \DateTimeImmutable('2026-02-03 04:05:06');
        $a->data = "\0\xff'\\";
        $a->kind = Kind::B;
        foreach ($r->request->all('tags') as $t) {
            $a->tags->add($this->em->find(Tag::class, $t) ?? new Tag($t));
        }
        $a->remarks->add(new Remark('first', $a));
        try {
            $this->em->persist($a);
            $this->em->flush();
        } catch (UniqueConstraintViolationException $e) {
            return $this->json(['error' => $e->getMessage(), 'code' => $e->getCode(), 'state' => $e->getSQLState()], 409);
        }
        $this->em->clear();

        return $this->json(self::show($this->em->find(Article::class, $a->id)), 201);
    }

    #[Route('/articles/{id}', methods: ['GET'], requirements: ['id' => '\d+'])]
    public function one(#[MapEntity] Article $a): JsonResponse
    {
        return $this->json(self::show($a));
    }

    #[Route('/articles/{id}', methods: ['PUT'], requirements: ['id' => '\d+'])]
    public function edit(#[MapEntity] Article $a, Request $r): JsonResponse
    {
        $a->live = !$a->live;
        $a->title = $r->getPayload()->getString('title');
        $a->remarks->add(new Remark('edited', $a));
        $this->em->flush();

        return $this->json(self::show($a));
    }

    #[Route('/articles/{id}', methods: ['DELETE'], requirements: ['id' => '\d+'])]
    public function drop(#[MapEntity] Article $a): Response
    {
        $this->em->remove($a);
        $this->em->flush();

        return new Response(status: 204);
    }

    #[Route('/note', methods: ['POST'])]
    public function note(Request $r, MessageBusInterface $bus): JsonResponse
    {
        $bus->dispatch(new Note($r->request->getString('text')));

        return $this->json(['articles' => $this->em->getRepository(Article::class)->count([])]);
    }

    #[Route('/sql', methods: ['GET'])]
    public function sql(Connection $c): JsonResponse
    {
        $rolledBack = null;
        try {
            $c->transactional(function (Connection $c) {
                $c->executeStatement('UPDATE article SET price = price + ?', ['1.25']);
                $c->executeStatement('INSERT INTO nowhere VALUES (1)');
            });
        } catch (\Exception $e) {
            $rolledBack = $e::class.': '.$e->getMessage();
        }

        return $this->json([
            'rows' => $c->fetchAllAssociative('SELECT id, title, price, live, big, at FROM article WHERE id IN (?) ORDER BY id', [[1, 2, 3]], [\Doctrine\DBAL\ArrayParameterType::INTEGER]),
            'pairs' => $c->fetchAllKeyValue('SELECT kind, COUNT(*) FROM article GROUP BY kind ORDER BY kind'),
            'error' => $rolledBack,
            'tables' => array_map(fn ($t) => $t->getObjectName()->toString(), $c->createSchemaManager()->introspectTables()),
        ]);
    }
}
