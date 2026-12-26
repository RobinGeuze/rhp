<?php

namespace App\Entity;

use Doctrine\ORM\Mapping as ORM;

#[ORM\Entity]
class Remark
{
    #[ORM\Id, ORM\GeneratedValue, ORM\Column] public ?int $id = null;
    #[ORM\Column(length: 200)] public string $text = '';
    #[ORM\ManyToOne(inversedBy: 'remarks')] #[ORM\JoinColumn(nullable: false)] public ?Article $article = null;
    public function __construct(string $t, Article $a)
    {
        $this->text = $t;
        $this->article = $a;
    }
}
