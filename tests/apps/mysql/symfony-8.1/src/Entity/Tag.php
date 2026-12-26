<?php

namespace App\Entity;

use Doctrine\ORM\Mapping as ORM;

#[ORM\Entity]
class Tag
{
    #[ORM\Id, ORM\Column(length: 20)] public string $name;
    public function __construct(string $n)
    {
        $this->name = $n;
    }
}
