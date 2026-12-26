<?php

namespace App\Message;

final class Note
{
    public function __construct(public string $text, public bool $fail = false)
    {
    }
}
