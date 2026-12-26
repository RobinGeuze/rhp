<?php

namespace App\Entity;

use Doctrine\Common\Collections\{ArrayCollection, Collection};
use Doctrine\DBAL\Types\Types;
use Doctrine\ORM\Mapping as ORM;

enum Kind: string
{
    case A = 'a';
    case B = 'b';
}
#[ORM\Entity] #[ORM\Table(name: 'article')] #[ORM\Index(columns: ['kind', 'at'])]
class Article
{
    #[ORM\Id, ORM\GeneratedValue, ORM\Column] public ?int $id = null;
    #[ORM\Column(length: 120, unique: true)] public string $title = '';
    #[ORM\Column(type: Types::TEXT, nullable: true)] public ?string $body = null;
    #[ORM\Column(type: Types::JSON)] public array $meta = [];
    #[ORM\Column(type: Types::DECIMAL, precision: 12, scale: 4)] public string $price = '0';
    #[ORM\Column] public float $ratio = 0.0;
    #[ORM\Column] public bool $live = false;
    #[ORM\Column(type: Types::BIGINT, options: ['unsigned' => true])] public int|string $big = 0;
    #[ORM\Column] public ?\DateTimeImmutable $at = null;
    #[ORM\Column(type: Types::BLOB, nullable: true)] public $data = null;
    #[ORM\Column(length: 10, enumType: Kind::class)] public Kind $kind = Kind::A;
    #[ORM\Version, ORM\Column(type: Types::INTEGER)] public int $version = 1;
    #[ORM\OneToMany(targetEntity: Remark::class, mappedBy: 'article', cascade: ['persist', 'remove'])] public Collection $remarks;
    #[ORM\ManyToMany(targetEntity: Tag::class, cascade: ['persist'])] #[ORM\JoinTable(name: 'article_tag')] #[ORM\InverseJoinColumn(name: 'tag_name', referencedColumnName: 'name')] public Collection $tags;
    public function __construct(string $t = '')
    {
        $this->title = $t;
        $this->remarks = new ArrayCollection();
        $this->tags = new ArrayCollection();
    }
}
