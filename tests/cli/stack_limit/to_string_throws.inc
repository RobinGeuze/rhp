<?php
class E extends Exception { function __toString(): string { throw new E('again'); } }
throw new E('first');
